use super::*;
use eui::WidgetExt;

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
            let Some(widget) = widget.as_any_mut().downcast_mut::<W>() else {
                return;
            };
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

struct EventRowHandles {
    unbind: WidgetId,
    choice: WidgetId,
    label: WidgetId,
    menu: WidgetId,
    action: WidgetId,
}

impl EventRowHandles {
    fn from_row(row: &editor_ui_shared::TemplateInstance) -> Option<Self> {
        Some(Self {
            unbind: row.id("ui-row-unbind")?,
            choice: row.id("ui-row-bind")?,
            label: row.id("ui-row-event-label")?,
            menu: row.id("ui-row-more")?,
            action: row.id("ui-row-toggle")?,
        })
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
            self.chrome.title,
            "selection",
            selection.map_or("请选择控件", |(title, _)| title.as_str()),
        );
        let icon = selection.and_then(|(_, icon)| icon.as_ref());
        updates.visibility(
            ui,
            self.chrome.type_icon_visible,
            "selection",
            icon.is_some(),
        );
        updates.visibility(
            ui,
            self.chrome.search_visible,
            "selection",
            selection.is_some(),
        );
        updates.patch::<eui::Icon>(
            ui,
            self.chrome.type_icon,
            "selection",
            |widget| widget.icon_ref() != icon,
            |widget| widget.set_ref(icon.cloned()),
        );
        let query = &self.search_query;
        // 搜索计数与空状态：无匹配时明确提示，而不是一片空白。
        let match_count = if query.is_empty() {
            String::new()
        } else {
            let count = self
                .schema
                .iter()
                .filter(|f| {
                    !matches!(f.key.as_str(), "slot.section" | "attribute.section")
                        && field_matches_query(f, query)
                })
                .count()
                + self
                    .events
                    .values()
                    .filter(|event| event_matches_query(event, query))
                    .count();
            if count == 0 {
                "无匹配".to_owned()
            } else {
                format!("{count} 项")
            }
        };
        updates.label(ui, self.chrome.search_count, "search.count", &match_count);
        updates.visibility(
            ui,
            self.chrome.search_empty_visible,
            "search.empty",
            match_count == "无匹配",
        );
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
        let has_core_typography = self
            .schema
            .iter()
            .any(|f| groups::is_core_typography_attribute(&f.key));
        for (id, field, visible) in [
            (self.chrome.slot_visible, "slot.section", slot_visible),
            (
                self.chrome.event_visible,
                "behavior.section",
                self.events
                    .values()
                    .any(|event| event_matches_query(event, query)),
            ),
            (
                self.chrome.typography_visible,
                "typography.section",
                self.schema.iter().any(|f| {
                    groups::is_typography_attribute(&f.key, has_core_typography)
                        && field_matches_query(f, query)
                }),
            ),
            (
                self.chrome.attribute_visible,
                "attribute.section",
                self.schema.iter().any(|f| {
                    f.key.starts_with("attribute.")
                        && f.key != "attribute.section"
                        && f.key != crate::inspector_schema::RENDER_SURFACE_FIELD
                        && !groups::is_typography_attribute(&f.key, has_core_typography)
                        && field_matches_query(f, query)
                }),
            ),
            (
                self.chrome.render_visible,
                "render.section",
                self.schema.iter().any(|f| {
                    f.key == crate::inspector_schema::RENDER_SURFACE_FIELD
                        && field_matches_query(f, query)
                }),
            ),
            (
                self.chrome.padding_visible,
                "padding.section",
                padding_visible,
            ),
            (
                self.chrome.coordinate_visible,
                "coordinates.section",
                self.schema
                    .iter()
                    .any(|f| is_coordinate(&f.key) && field_matches_query(f, query)),
            ),
        ] {
            updates.visibility(ui, id, field, visible);
        }
        // 搜索时自动展开有命中的折叠组，否则命中行藏在折叠组里不可见。
        if !query.is_empty() {
            for (group, key) in [
                (self.chrome.coordinate_group, "coordinates"),
                (self.chrome.slot_group, "slot"),
                (self.chrome.padding_group, "padding"),
                (self.chrome.typography_group, "typography"),
                (self.chrome.attribute_group, "attributes"),
                (self.chrome.render_group, "render"),
                (self.chrome.event_group, "events"),
            ] {
                updates.patch::<eui::Collapse>(
                    ui,
                    group,
                    "search.expand",
                    |collapse| collapse.item(key).is_some_and(|item| !item.is_expanded()),
                    |collapse| {
                        collapse.set_expanded(key, true);
                    },
                );
            }
        }
        if let Some(heading) = heading {
            updates.patch::<eui::Collapse>(
                ui,
                self.chrome.slot_group,
                "slot.section",
                |group| {
                    group
                        .item("slot")
                        .is_some_and(|item| item.label() != heading.label)
                },
                |group| {
                    if let Some(item) = group.item_mut("slot") {
                        item.set_label(&heading.label);
                    }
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
        let Some(handles) = EventRowHandles::from_row(row) else {
            return;
        };
        let EventRowHandles {
            unbind,
            choice,
            label: label_id,
            menu,
            action,
        } = handles;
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
            self.set_event_option_revision(key, frame.revision);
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
            let source_text = if key.variant == "vector-v1" {
                format!("上 · 右 · 下 · 左 · {label}")
            } else if key.variant == "vector2-v1" {
                format!("横 · 纵 · {label}")
            } else if key.variant == "font-family-v1" {
                font_catalog::font_family_source_and_placeholder(label, spec).0
            } else {
                label.to_owned()
            };
            if let Some(source_id) = row.id("ui-row-source") {
                updates.label(ui, source_id, &key.field, &source_text);
            }
            let enabled = editing && attribute.resettable;
            if let Some(paste_id) = row.id("ui-row-paste") {
                let paste_enabled = editing && self.field_clipboard.is_some();
                updates.patch::<eui::Button>(
                    ui,
                    paste_id,
                    &key.field,
                    |button| button.is_enabled() != paste_enabled,
                    |button| button.set_enabled(paste_enabled),
                );
            }
            if let Some(reset_id) = row.id("ui-row-reset") {
                const RESET_ICON_SIZE: f32 = 13.;
                updates.patch::<eui::Button>(
                    ui,
                    reset_id,
                    &key.field,
                    |button| {
                        button.is_enabled() != enabled || button.icon_size() != RESET_ICON_SIZE
                    },
                    |button| {
                        button.set_icon_size(RESET_ICON_SIZE);
                        button.set_enabled(enabled);
                    },
                );
            }
        } else if let Some(reset_id) = row.id("ui-row-reset") {
            // 非 attribute 字段：有默认值且当前值不同（或多选混合）时可重置。
            let enabled = editing
                && spec
                    .default_value
                    .as_ref()
                    .is_some_and(|default| spec.mixed || !matches_field_value(spec, default));
            const RESET_ICON_SIZE: f32 = 13.;
            updates.patch::<eui::Button>(
                ui,
                reset_id,
                &key.field,
                |button| button.is_enabled() != enabled || button.icon_size() != RESET_ICON_SIZE,
                |button| {
                    button.set_icon_size(RESET_ICON_SIZE);
                    button.set_enabled(enabled);
                },
            );
        }
        match key.variant.as_str() {
            "boolean-v1" => {
                let checked = spec.value == "true";
                if let Some(bool_id) = row.id("ui-row-boolean") {
                    updates.patch::<eui::Checkbox>(
                        ui,
                        bool_id,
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
            }
            "vector-v1" | "vector2-v1" => {
                // Insets：CSS 顺序 上 右 下 左（1 值全同、2 值纵/横）；
                // Vector2：横 纵（1 值全同，逗号分隔亦可）。
                let parsed: Vec<f64> = spec
                    .value
                    .split(|ch: char| ch.is_whitespace() || ch == ',')
                    .filter(|part| !part.is_empty())
                    .filter_map(|part| part.trim_end_matches("px").parse().ok())
                    .collect();
                let values: Vec<f64> = if key.variant == "vector2-v1" {
                    match parsed.as_slice() {
                        [all] => vec![*all; 2],
                        [x, y, ..] => vec![*x, *y],
                        _ => vec![0.0; 2],
                    }
                } else {
                    match parsed.as_slice() {
                        [all] => vec![*all; 4],
                        [vertical, horizontal] => {
                            vec![*vertical, *horizontal, *vertical, *horizontal]
                        }
                        [top, right, bottom, left] => vec![*top, *right, *bottom, *left],
                        _ => vec![0.0; 4],
                    }
                };
                for (index, value) in values.into_iter().enumerate() {
                    if let Some(id) = row.id(&format!("ui-row-v{index}")) {
                        updates.patch::<eui::InputNumber>(
                            ui,
                            id,
                            &key.field,
                            |input| {
                                input.is_read_only() == editing
                                    || (!spec.mixed && input.value() != value)
                            },
                            |input| {
                                if !spec.mixed {
                                    input.set_value(value);
                                }
                                input.set_read_only(!editing);
                            },
                        );
                    }
                }
            }
            "icon-v1" => {
                let options = icon_options();
                let value = (!spec.mixed).then_some(spec.value.as_str());
                let placeholder = if spec.mixed {
                    "多个值"
                } else if spec.value.is_empty() {
                    "选择图标…"
                } else {
                    &spec.value
                };
                if let Some(choice_id) = row.id("ui-row-choice") {
                    updates.patch::<eui::Select>(
                        ui,
                        choice_id,
                        &key.field,
                        |select| {
                            !select.show_search()
                                || select.options() != options
                                || select.placeholder() != placeholder
                                || select.value()
                                    != value.filter(|value| {
                                        options.iter().any(|option| option.value() == *value)
                                    })
                                || select.is_enabled() != editing
                        },
                        |select| {
                            if !select.show_search() {
                                select.set_show_search(true);
                            }
                            if select.options() != options {
                                select.set_option_items(options.clone());
                            }
                            if select.placeholder() != placeholder {
                                select.set_placeholder_override(Some(placeholder.into()));
                            }
                            select.set_value(value);
                            select.set_enabled(editing);
                        },
                    );
                }
            }
            "choice-v1" => {
                let options = choices(spec);
                let value = (!spec.mixed).then_some(spec.value.as_str());
                let placeholder = if spec.mixed { "多个值" } else { &spec.value };
                if let Some(choice_id) = row.id("ui-row-choice") {
                    updates.patch::<eui::Select>(
                        ui,
                        choice_id,
                        &key.field,
                        |select| {
                            select.options() != options
                                || select.placeholder() != placeholder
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
                            if select.placeholder() != placeholder {
                                select.set_placeholder_override(Some(placeholder.into()));
                            }
                            select.set_value(value);
                            select.set_enabled(editing);
                        },
                    );
                }
            }
            "font-family-v1" => {
                let current = (!spec.mixed).then_some(spec.value.as_str());
                let (groups, options) = font_catalog::font_family_picker_items(current);
                let (_, placeholder) = font_catalog::font_family_source_and_placeholder("", spec);
                let selected_value = current
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .filter(|value| options.iter().any(|option| option.value() == *value));
                if let Some(choice_id) = row.id("ui-row-choice") {
                    updates.patch::<eui::Select>(
                        ui,
                        choice_id,
                        &key.field,
                        |select| {
                            !select.show_search()
                                || select.popup_row_limit() != Some(10)
                                || select.options() != options
                                || select.placeholder() != placeholder
                                || select.value() != selected_value
                                || select.is_enabled() != editing
                        },
                        |select| {
                            if !select.show_search() {
                                select.set_show_search(true);
                            }
                            if select.popup_row_limit() != Some(10) {
                                select.set_popup_row_limit(Some(10));
                            }
                            select.set_option_groups(groups.clone());
                            if select.options() != options {
                                select.set_option_items(options.clone());
                            }
                            if select.placeholder() != placeholder {
                                select.set_placeholder_override(Some(placeholder.clone()));
                            }
                            select.set_value(selected_value);
                            select.set_enabled(editing);
                        },
                    );
                }
            }
            "segmented-v1" => {
                let options = choices(spec);
                let target_index = (!spec.mixed)
                    .then(|| {
                        options
                            .iter()
                            .position(|option| option.value() == spec.value)
                    })
                    .flatten();
                if let Some(segmented_id) = row.id("ui-row-segmented") {
                    updates.patch::<eui::SegmentedControl>(
                        ui,
                        segmented_id,
                        &key.field,
                        |control| {
                            let labels_match = control.segments().len() == options.len()
                                && control
                                    .segments()
                                    .iter()
                                    .zip(&options)
                                    .all(|(seg, opt)| seg.label == opt.label());
                            !labels_match
                                || !control.is_controlled()
                                || control.selected_index() != target_index
                                || control.is_enabled() != editing
                        },
                        |control| {
                            let labels_match = control.segments().len() == options.len()
                                && control
                                    .segments()
                                    .iter()
                                    .zip(&options)
                                    .all(|(seg, opt)| seg.label == opt.label());
                            if !labels_match {
                                let items: Vec<_> = options
                                    .iter()
                                    .map(|opt| {
                                        eui::SegmentItem::new(opt.label()).with_selection_value(
                                            UiActionValue::Text(opt.value().to_owned()),
                                        )
                                    })
                                    .collect();
                                control.set_segments(items);
                            }
                            control.set_controlled(true);
                            if let Some(index) = target_index {
                                control.set_selected_index(index);
                            } else {
                                control.set_selection(None);
                            }
                            control.set_enabled(editing);
                        },
                    );
                }
            }
            "alignment-v1" => {
                let UiInspectorEditorKind::Alignment(axis) = spec.editor else {
                    unreachable!("alignment row requires a projected axis")
                };
                if let Some(align_id) = row.id("ui-row-alignment") {
                    updates.patch::<AlignmentStripWidget>(
                        ui,
                        align_id,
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
            }
            "anchor-v1" => {
                if let Some(anchor_id) = row.id("ui-row-anchor") {
                    updates.patch::<AnchorPresetPickerWidget>(
                        ui,
                        anchor_id,
                        &key.field,
                        |picker| picker.value() != spec.value || picker.is_enabled() != editing,
                        |picker| {
                            picker.set_value(&spec.value);
                            picker.set_enabled(editing);
                        },
                    );
                }
            }
            "toggle-v1" => {
                let label = format!("{}   {}", spec.label, spec.value);
                if let Some(toggle_id) = row.id("ui-row-toggle") {
                    updates.patch::<eui::Button>(
                        ui,
                        toggle_id,
                        &key.field,
                        |button| button.label() != label || button.is_enabled() != editing,
                        |button| {
                            button.set_label(&label);
                            button.set_enabled(editing);
                        },
                    );
                }
            }
            "label-v1" => {}
            _ => {
                let Some(id) = row.id("ui-row-text") else {
                    return;
                };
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
            || matches!(key.variant.as_str(), "number-v1" | "slider-v1")
                && ui.runtime().scene().with_widget(id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::InputNumber>()
                        .is_some_and(eui::InputNumber::has_unconfirmed_edit)
                }) == Some(true);
        let display = if spec.mixed { "" } else { &spec.value };
        self.set_projected_value(key, display.into());
        let mut accepted = false;
        if let Some(submission) = self.row_submitted_mut(key)
            && let Some(pending) = &mut submission.pending
        {
            pending.saw_busy |= frame.busy;
            if frame.busy {
                pending.baseline_error = frame.error.clone();
            } else {
                let rejection = if let Some(error) = frame.error.as_deref()
                    && frame.error != pending.baseline_error
                {
                    Some(format!("提交未被接受：{error}；请重新确认"))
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
        self.prune_empty_submitted();
        if !focused && self.row_submitted(key).is_none() {
            self.take_draft_lease(key);
        }
        let placeholder = if spec.mixed {
            "多个值"
        } else if spec.key == "slot.item.margin" {
            "单值或左,上,右,下"
        } else {
            ""
        };
        let placeholder_changed = if !matches!(key.variant.as_str(), "number-v1" | "slider-v1") {
            self.replace_placeholder(key, placeholder) != Some(placeholder)
        } else {
            false
        };
        let slider_id = self.rows.row(key).and_then(|row| row.id("ui-row-slider"));
        let submission = self.row_submitted(key);
        let rejected = submission.and_then(|item| item.rejected.as_ref());
        let value = rejected
            .map(|(value, _)| value.as_str())
            .or_else(|| {
                submission
                    .and_then(|item| item.pending.as_ref().map(|pending| pending.value.as_str()))
            })
            .or_else(|| ((!focused && !self.has_draft_lease(key)) || accepted).then_some(display));
        if matches!(key.variant.as_str(), "number-v1" | "slider-v1") {
            let value = value.and_then(|value| value.parse::<f64>().ok());
            // bounds/step 来自描述符元数据，随 spec 走，不再按字段名查表。
            if key.variant == "slider-v1"
                && let (Some(min), Some(max)) = (spec.min, spec.max)
                && let Some(slider_id) = slider_id
            {
                updates.patch::<eui::Slider>(
                    ui,
                    slider_id,
                    &key.field,
                    |slider| {
                        value.is_some_and(|value| slider.value() != value as f32)
                            || slider.is_enabled() != editable
                    },
                    |slider| {
                        slider.set_bounds(min as f32, max as f32);
                        slider.set_step(spec.step.map(|step| step as f32));
                        if let Some(value) = value {
                            slider.set_value(value as f32);
                        }
                        slider.set_enabled(editable);
                    },
                );
            }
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
                    if spec.min.is_some() || spec.max.is_some() {
                        input.set_bounds(spec.min, spec.max);
                    }
                    if let Some(step) = spec.step {
                        input.set_step(step);
                    }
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

/// 内置图标目录选项（引用选择器）：来自 cell_icons 内置包描述符，
/// 与运行时图标注册同源；进程内只构建一次。
fn icon_options() -> Vec<eui::SelectOption> {
    thread_local! {
        static OPTIONS: Vec<eui::SelectOption> = cell_icons::builtin::pack()
            .map(|pack| {
                let mut options: Vec<_> = pack
                    .icons
                    .iter()
                    .map(|icon| {
                        eui::SelectOption::new(icon.key.as_str(), icon.key.as_str())
                    })
                    .collect();
                options.sort_by(|a, b| a.value().cmp(b.value()));
                options.dedup_by(|a, b| a.value() == b.value());
                options
            })
            .unwrap_or_default();
    }
    OPTIONS.with(|options| options.clone())
}
