use eui::WidgetExt;
use super::*;

#[derive(Default)]
pub(super) struct Updates {
    pub reads: Vec<String>,
    pub read_count: usize,
    pub writes: Vec<String>,
    pub layouts: usize,
    pub mounted: usize,
    pub removed: usize,
}

impl Updates {
    pub fn changed(&self) -> bool {
        !self.writes.is_empty() || self.layouts > 0
    }

    pub fn patch<W: Widget + 'static>(
        &mut self,
        ui: &mut DeclarativeUi,
        id: WidgetId,
        key: &str,
        changed: impl FnOnce(&W) -> bool,
        apply: impl FnOnce(&mut W),
    ) {
        let scene = ui.runtime_mut().scene_mut();
        // 只读比较先于可变访问，避免相同值导致场景失效。
        if scene.with_widget(id, |widget| {
            widget.as_any().downcast_ref::<W>().is_some_and(changed)
        }) != Some(true)
        {
            return;
        }
        scene.with_widget_mut_preserving_structure(id, |widget| {
            let widget = widget.as_any_mut().downcast_mut::<W>().unwrap();
            let layout_before = widget.invalidation().needs_layout();
            apply(widget);
            self.layouts += usize::from(!layout_before && widget.invalidation().needs_layout());
            if !self.writes.iter().any(|field| field == key) {
                self.writes.push(key.into());
            }
        });
    }

    fn label(&mut self, ui: &mut DeclarativeUi, id: WidgetId, key: &str, value: &str) {
        self.patch::<eui::Label>(
            ui,
            id,
            key,
            |label| label.text() != value,
            |label| label.set_text(value),
        );
    }

    fn visibility(&mut self, ui: &mut DeclarativeUi, id: WidgetId, key: &str, visible: bool) {
        let desired = if visible {
            eui::WidgetVisibility::Visible
        } else {
            eui::WidgetVisibility::Collapsed
        };
        self.patch::<eui::Visibility>(
            ui,
            id,
            key,
            |widget| widget.visibility() != desired,
            |widget| widget.set_visibility(desired),
        );
    }
}

impl UiWidgetInspector {
    pub(super) fn present_sections(
        &self,
        ui: &mut DeclarativeUi,
        selection: Option<&(String, Option<eui::IconRef>)>,
        updates: &mut Updates,
    ) {
        let heading = self.schema.iter().find(|spec| spec.key == "slot.section");
        updates.label(
            ui,
            self.title,
            "selection",
            selection.map_or("请选择控件", |(title, _)| title.as_str()),
        );
        let icon = selection.and_then(|(_, icon)| icon.as_ref());
        updates.visibility(ui, self.type_icon_visible, "selection", icon.is_some());
        updates.visibility(ui, self.search_visible, "selection", selection.is_some());
        updates.patch::<eui::Icon>(
            ui,
            self.type_icon,
            "selection",
            |widget| widget.icon_ref() != icon,
            |widget| widget.set_ref(icon.cloned()),
        );
        let query = &self.search_query;
        let slot_visible = heading.is_some()
            && (query.is_empty()
                || self.schema.iter().any(|f| {
                    f.key != "slot.section"
                        && !is_coordinate(&f.key)
                        && (f.key.starts_with("slot.") || f.key.starts_with("anchor."))
                        && field_matches_query(f, query)
                }));
        let padding_visible = self.schema.iter().any(|f| {
            if query.is_empty() {
                f.key.starts_with("slot.item.margin.")
            } else {
                (f.key == "slot.item.margin" || f.key.starts_with("slot.item.margin."))
                    && field_matches_query(f, query)
            }
        });
        for (id, field, visible) in [
            (self.slot_visible, "slot.section", slot_visible),
            (
                self.event_visible,
                "behavior.section",
                self.events
                    .values()
                    .any(|event| event_matches_query(event, query)),
            ),
            (
                self.attribute_visible,
                "attribute.section",
                self.schema.iter().any(|f| {
                    f.key.starts_with("attribute.")
                        && f.key != "attribute.section"
                        && f.key != crate::inspector_schema::RENDER_SURFACE_FIELD
                        && field_matches_query(f, query)
                }),
            ),
            (
                self.render_visible,
                "render.section",
                self.schema.iter().any(|f| {
                    f.key == crate::inspector_schema::RENDER_SURFACE_FIELD
                        && field_matches_query(f, query)
                }),
            ),
            (self.padding_visible, "padding.section", padding_visible),
            (
                self.coordinate_visible,
                "coordinates.section",
                self.schema
                    .iter()
                    .any(|f| is_coordinate(&f.key) && field_matches_query(f, query)),
            ),
        ] {
            updates.visibility(ui, id, field, visible);
        }
        if let Some(heading) = heading {
            updates.patch::<eui::Collapse>(
                ui,
                self.slot_group,
                "slot.section",
                |group| {
                    group
                        .item("slot")
                        .is_some_and(|item| item.label() != heading.label)
                },
                |group| {
                    group.item_mut("slot").unwrap().set_label(&heading.label);
                },
            );
        }
    }

    pub(super) fn present_event(
        &mut self,
        ui: &mut DeclarativeUi,
        key: &Key,
        event: &UiBehaviorEvent,
        frame: &UiInspectorFrame,
        updates: &mut Updates,
    ) {
        let Some(row) = self.rows.row(key) else {
            return;
        };
        let unbind = row.id("ui-row-unbind").unwrap();
        let choice = row.id("ui-row-bind").unwrap();
        let label_id = row.id("ui-row-event-label").unwrap();
        let menu = row.id("ui-row-more").unwrap();
        let action = row.id("ui-row-toggle").unwrap();
        let unbind_enabled = event.has_handler && self.editable && !event.shared_source;
        let bind_enabled = !event.has_handler && self.editable && !event.candidates.is_empty();
        updates.patch::<eui::Button>(
            ui,
            unbind,
            &key.field,
            |button| button.is_enabled() != unbind_enabled,
            |button| button.set_enabled(unbind_enabled),
        );

        let mut items = vec![eui::SelectOption::new("none", "绑定已有同类事件…")];
        items.extend(
            event
                .candidates
                .iter()
                .enumerate()
                .map(|(i, (label, _, _))| {
                    eui::SelectOption::new(format!("bind:{}:{i}", frame.revision), label)
                }),
        );
        let mut options_updated = false;
        updates.patch::<eui::Select>(
            ui,
            choice,
            &key.field,
            |select| select.is_enabled() != bind_enabled || select.options() != items,
            |select| {
                if select.options() != items {
                    select.set_option_items(items.clone());
                    select.set_selected(Some(0));
                    options_updated = true;
                }
                select.set_enabled(bind_enabled);
            },
        );
        if options_updated {
            self.event_option_revisions
                .insert(key.clone(), frame.revision);
        }
        let label = event_label(&event.host_event);
        updates.label(ui, label_id, &key.field, label);
        updates.patch::<eui::Dropdown>(
            ui,
            menu,
            &key.field,
            |menu| {
                menu.menu().item_enabled("unbind") != Some(unbind_enabled)
                    || menu.menu().item_enabled("bind-options") != Some(bind_enabled)
            },
            |menu| {
                menu.menu_mut().set_item_enabled("unbind", unbind_enabled);
                menu.menu_mut()
                    .set_item_enabled("bind-options", bind_enabled);
            },
        );
        let action_enabled = (event.shared_source
            || event.has_handler
            || (self.editable && event.runtime_supported))
            && self.event_context_available;
        updates.patch::<eui::Button>(
            ui,
            action,
            &key.field,
            |_| true,
            |button| {
                button.set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
                button.set_label("");
                button.set_semantics_label(Some(format!(
                    "{}{label}{}",
                    if event.shared_source {
                        "查看来源："
                    } else if event.has_handler {
                        "打开事件："
                    } else {
                        "添加事件："
                    },
                    if !event.has_handler && !event.runtime_supported {
                        "（安全宿主尚未支持）"
                    } else {
                        ""
                    }
                )));
                button.set_icon_ref(Some(if event.has_handler || event.shared_source {
                    cell_icons::builtin::editor::EVENT_BOUND
                } else {
                    cell_icons::builtin::editor::EVENT_UNBOUND
                }));
                button.set_enabled(action_enabled);
            },
        );
    }

    pub(super) fn present_field(
        &mut self,
        ui: &mut DeclarativeUi,
        key: &Key,
        spec: &UiInspectorFieldSpec,
        frame: &UiInspectorFrame,
        updates: &mut Updates,
    ) {
        let Some(row) = self.rows.row(key) else {
            return;
        };
        let editing = self.editable
            && !matches!(
                spec.editor,
                UiInspectorEditorKind::ReadOnly | UiInspectorEditorKind::Heading
            );
        if let Some(id) = row.id("ui-row-label") {
            let text = if matches!(
                spec.editor,
                UiInspectorEditorKind::ReadOnly | UiInspectorEditorKind::Heading
            ) && !spec.value.is_empty()
            {
                format!("{}   {}", spec.label, spec.value)
            } else {
                spec.label.clone()
            };
            updates.label(ui, id, &key.field, &text);
        }
        if let Some(attribute) = &spec.attribute {
            let label = match attribute.source {
                crate::inspector_schema::UiInspectorValueSource::Default => "默认 / 主题",
                crate::inspector_schema::UiInspectorValueSource::CssLiteral => "来自 CSS",
                crate::inspector_schema::UiInspectorValueSource::CssToken => {
                    "来自 CSS · 主题 token"
                }
                crate::inspector_schema::UiInspectorValueSource::Literal => "此控件自定义",
                crate::inspector_schema::UiInspectorValueSource::Token => "此控件 · 主题 token",
                crate::inspector_schema::UiInspectorValueSource::Mixed => "来源 / 值不同",
            };
            updates.label(ui, row.id("ui-row-source").unwrap(), &key.field, label);
            let enabled = editing && attribute.resettable;
            updates.patch::<eui::Button>(
                ui,
                row.id("ui-row-reset").unwrap(),
                &key.field,
                |button| button.is_enabled() != enabled,
                |button| button.set_enabled(enabled),
            );
        }
        match key.variant.as_str() {
            "boolean-v1" => {
                let checked = spec.value == "true";
                updates.patch::<eui::Checkbox>(
                    ui,
                    row.id("ui-row-boolean").unwrap(),
                    &key.field,
                    |widget| {
                        widget.is_checked() != checked
                            || widget.is_indeterminate() != spec.mixed
                            || widget.is_enabled() != editing
                    },
                    |widget| {
                        widget.set_checked(checked);
                        widget.set_indeterminate(spec.mixed);
                        widget.set_enabled(editing);
                    },
                );
            }
            "choice-v1" => {
                let options = choices(spec);
                let value = (!spec.mixed).then_some(spec.value.as_str());
                let placeholder = if spec.mixed { "多个值" } else { &spec.value };
                updates.patch::<eui::Select>(
                    ui,
                    row.id("ui-row-choice").unwrap(),
                    &key.field,
                    |select| {
                        select.options() != options
                            || select.style().placeholder != placeholder
                            || select.value()
                                != value.filter(|value| {
                                    options.iter().any(|option| option.value() == *value)
                                })
                            || select.is_enabled() != editing
                    },
                    |select| {
                        if select.options() != options {
                            select.set_option_items(options.clone());
                        }
                        if select.style().placeholder != placeholder {
                            select.style_mut().placeholder = placeholder.into();
                        }
                        select.set_value(value);
                        select.set_enabled(editing);
                    },
                );
            }
            "alignment-v1" => {
                let UiInspectorEditorKind::Alignment(axis) = spec.editor else {
                    unreachable!("alignment row requires a projected axis")
                };
                updates.patch::<AlignmentStripWidget>(
                    ui,
                    row.id("ui-row-alignment").unwrap(),
                    &key.field,
                    |widget| {
                        widget.selected() != AlignmentChoice::parse(&spec.value)
                            || widget.is_enabled() != editing
                            || widget.axis() != axis
                    },
                    |widget| {
                        widget.set_axis(axis);
                        widget.set_selected(AlignmentChoice::parse(&spec.value));
                        widget.set_enabled(editing);
                    },
                );
            }
            "anchor-v1" => {
                updates.patch::<AnchorPresetPickerWidget>(
                    ui,
                    row.id("ui-row-anchor").unwrap(),
                    &key.field,
                    |picker| picker.value() != spec.value || picker.is_enabled() != editing,
                    |picker| {
                        picker.set_value(&spec.value);
                        picker.set_enabled(editing);
                    },
                );
            }
            "toggle-v1" => {
                let label = format!("{}   {}", spec.label, spec.value);
                updates.patch::<eui::Button>(
                    ui,
                    row.id("ui-row-toggle").unwrap(),
                    &key.field,
                    |button| button.label() != label || button.is_enabled() != editing,
                    |button| {
                        button.set_label(&label);
                        button.set_enabled(editing);
                    },
                );
            }
            "label-v1" => {}
            _ => {
                let id = row.id("ui-row-text").unwrap();
                self.present_text(ui, id, key, spec, frame, editing, updates);
                if key.variant == "color-v1" {
                    self.sync_color_row(ui, key, spec, editing, updates);
                    self.sync_color_feedback(ui, key, updates);
                } else if key.variant == "formula-v1" {
                    self.sync_formula_row(ui, key, editing, updates);
                }
            }
        }
    }

    fn present_text(
        &mut self,
        ui: &mut DeclarativeUi,
        id: WidgetId,
        key: &Key,
        spec: &UiInspectorFieldSpec,
        frame: &UiInspectorFrame,
        editable: bool,
        updates: &mut Updates,
    ) {
        let focused = ui.runtime().scene().focused_widget() == Some(id);
        let focused = focused
            || key.variant == "formula-v1" && self.formula_draft.is_some()
            || key.variant == "number-v1"
                && ui.runtime().scene().with_widget(id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::InputNumber>()
                        .is_some_and(eui::InputNumber::has_unconfirmed_edit)
                }) == Some(true);
        let display = if spec.mixed { "" } else { &spec.value };
        self.projected_values.insert(key.clone(), display.into());
        let mut accepted = false;
        if let Some(submission) = self.submitted.get_mut(key)
            && let Some(pending) = &mut submission.pending
        {
            pending.saw_busy |= frame.busy;
            if frame.busy {
                pending.baseline_error = frame.error.clone();
            } else {
                let rejection = if frame.error.is_some() && frame.error != pending.baseline_error {
                    Some(format!(
                        "提交未被接受：{}；请重新确认",
                        frame.error.as_deref().unwrap()
                    ))
                } else if frame.revision != pending.revision || pending.saw_busy {
                    if matches_field_value(spec, &pending.value) {
                        accepted = true;
                        None
                    } else if frame.revision != pending.revision {
                        Some("作者修订已变化，但字段未匹配确认候选；请核对后重新确认".into())
                    } else {
                        Some("尚未观察到字段更新；请核对后重新确认".into())
                    }
                } else {
                    None
                };
                if let Some(error) = rejection {
                    submission
                        .rejected
                        .get_or_insert_with(|| (pending.value.clone(), error));
                    submission.pending = None;
                } else if accepted {
                    submission.pending = None;
                }
            }
        }
        self.submitted
            .retain(|_, item| item.pending.is_some() || item.rejected.is_some());
        let submission = self.submitted.get(key);
        if !focused && submission.is_none() {
            self.draft_leases.remove(key);
        }
        let rejected = submission.and_then(|item| item.rejected.as_ref());
        let value = rejected
            .map(|(value, _)| value.as_str())
            .or_else(|| {
                submission
                    .and_then(|item| item.pending.as_ref().map(|pending| pending.value.as_str()))
            })
            .or_else(|| {
                ((!focused && !self.draft_leases.contains_key(key)) || accepted).then_some(display)
            });
        if key.variant == "number-v1" {
            let value = value.and_then(|value| value.parse::<f64>().ok());
            updates.patch::<eui::InputNumber>(
                ui,
                id,
                &key.field,
                |input| {
                    input.is_read_only() == editable
                        || value.is_some_and(|value| input.value() != input.normalize_value(value))
                        || rejected.is_some_and(|(_, error)| input.error() != Some(error))
                        || accepted && input.error().is_some()
                },
                |input| {
                    if let Some(value) = value {
                        input.set_value(value);
                    }
                    if let Some((_, error)) = rejected {
                        input.set_error(error);
                    } else if accepted {
                        input.clear_error();
                    }
                    input.set_read_only(!editable);
                },
            );
            return;
        }
        let placeholder = if spec.mixed {
            "多个值"
        } else if spec.key == "slot.item.margin" {
            "单值或左,上,右,下"
        } else {
            ""
        };
        let placeholder_changed =
            self.placeholders.insert(key.clone(), placeholder) != Some(placeholder);
        updates.patch::<eui::TextInput>(
            ui,
            id,
            &key.field,
            |input| {
                placeholder_changed
                    || input.is_read_only() == editable
                    || value.is_some_and(|value| input.text() != value)
                    || rejected.is_some_and(|(_, error)| input.error() != Some(error))
                    || (accepted && input.error().is_some())
            },
            |input| {
                input.set_placeholder(placeholder);
                if let Some(value) = value {
                    input.set_text(value);
                }
                if let Some((_, error)) = rejected {
                    input.set_error(error);
                } else if accepted {
                    input.clear_error();
                }
                input.set_read_only(!editable);
            },
        );
    }
}
