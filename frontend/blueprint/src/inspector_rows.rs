//! 保留式声明蓝图属性行；作者编辑仍进入 BlueprintViews 唯一的版本绑定动作队列。
use blueprint_editor::inspector_schema::{Field, FieldEditorKind};
use db::{AssetId, ProjectId};
use editor_ui_shared::{
    ParsedTemplate,
    field_rows::{FieldRowKey, KeyedFieldRows},
};
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, WidgetId,
};
use std::collections::{BTreeMap, BTreeSet};

use crate::blueprint_actions::BlueprintEditContext;
use crate::blueprint_surface::{
    BlueprintInspectorRefresh, BlueprintInspectorSnapshot, BlueprintInspectorSource, BlueprintViews,
};

#[path = "inspector_color.rs"]
mod color;
#[path = "inspector_library_error_mode.rs"]
mod library_error_mode;
#[path = "inspector_library_value.rs"]
mod library_value;

#[cfg(test)]
#[path = "inspector_library_error_mode_tests.rs"]
mod library_error_mode_tests;

#[cfg(test)]
#[path = "inspector_compound_tests.rs"]
mod compound_tests;

#[cfg(test)]
#[path = "inspector_property_v4_tests.rs"]
mod property_v4_tests;

#[cfg(test)]
#[path = "inspector_library_tests.rs"]
mod library_tests;

thread_local! {
    static LIBRARY_ERROR_MODE_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-library-error-mode", 1,
        include_str!("../ui/inspector_library_error_mode_row.eui.xml"),
        include_str!("../ui/inspector_row.eui.css"),
    ).expect("valid Blueprint library error mode field");
    static LIBRARY_VALUE_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-library-value", 1,
        include_str!("../ui/inspector_library_value_row.eui.xml"),
        include_str!("../ui/inspector_row.eui.css"),
    ).expect("valid Blueprint library value field");
    static LIBRARY_TEXT_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-library-text", 1,
        include_str!("../ui/inspector_library_text_row.eui.xml"),
        include_str!("../ui/inspector_row.eui.css"),
    ).expect("valid Blueprint library text field");
    static LIBRARY_BOOLEAN_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-library-boolean", 1,
        include_str!("../ui/inspector_library_boolean_row.eui.xml"),
        include_str!("../ui/inspector_row.eui.css"),
    ).expect("valid Blueprint library boolean field");
    static COLOR_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-color", 1,
        include_str!("../ui/inspector_color_row.eui.xml"),
        &format!("{}\n{}", include_str!("../ui/inspector_row.eui.css"), editor_ui_shared::color_editor::STYLES),
    ).expect("valid Blueprint color field");
    static TEXT_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-text", 1,
        include_str!("../ui/inspector_text_row.eui.xml"),
        include_str!("../ui/inspector_row.eui.css"),
    ).expect("valid Blueprint text field");
    static BOOLEAN_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-boolean", 1,
        include_str!("../ui/inspector_boolean_row.eui.xml"),
        include_str!("../ui/inspector_row.eui.css"),
    ).expect("valid Blueprint boolean field");
    static CHOICE_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-choice", 1,
        include_str!("../ui/inspector_choice_row.eui.xml"),
        include_str!("../ui/inspector_row.eui.css"),
    ).expect("valid Blueprint choice field");
}

type Target = (
    ProjectId,
    AssetId,
    blueprint_editor::GraphTarget,
    blueprint_editor::NodeId,
);

/// Work performed by the actual Inspector projection; counters exclude cached reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlueprintInspectorWork {
    pub descriptors: u64,
    pub values: u64,
    pub choices: u64,
    pub reconciles: u64,
    pub rows_created: u64,
    pub rows_removed: u64,
}

/// 声明式蓝图属性行协调器，管理稳定控件、局部草稿及提交反馈；作者写入沿 BlueprintViews 队列。
pub struct BlueprintInspectorRows {
    container: WidgetId,
    snapshot: Option<BlueprintInspectorSnapshot>,
    source: Option<BlueprintInspectorSource>,
    work: BlueprintInspectorWork,
    structure_dirty: bool,
    last_editable: bool,
    last_draft_editable: bool,
    last_operation_reason: Option<String>,
    color_draft: Option<color::ColorDraft>,
    library_value_draft: Option<library_value::LibraryValueDraft>,
    error_mode_draft: Option<library_error_mode::ErrorModeDraft>,
    library_value_errors: BTreeMap<FieldRowKey<Target>, String>,
    advanced_toggle: WidgetId,
    advanced_target: Option<Target>,
    show_advanced: bool,
    rows: KeyedFieldRows<Target>,
    current: Vec<FieldRowKey<Target>>,
    submitted: Option<FieldRowKey<Target>>,
    submitted_generation: u64,
    draft_leases: BTreeMap<FieldRowKey<Target>, BlueprintEditContext>,
    cancelled_blurs: BTreeSet<WidgetId>,
    baseline_values: BTreeMap<FieldRowKey<Target>, String>,
}

impl BlueprintInspectorRows {
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let container =
            output
                .id("blueprint-inspector-rows")
                .ok_or_else(|| DeclarativeError::Build {
                    tag: "BlueprintInspectorRows".into(),
                    message: "missing declared row container".into(),
                })?;
        Ok(Self {
            container,
            snapshot: None,
            source: None,
            work: BlueprintInspectorWork::default(),
            structure_dirty: true,
            last_editable: false,
            last_draft_editable: false,
            last_operation_reason: None,
            color_draft: None,
            library_value_draft: None,
            error_mode_draft: None,
            library_value_errors: BTreeMap::new(),
            advanced_toggle: output.id("blueprint-inspector-advanced").ok_or_else(|| {
                DeclarativeError::Build {
                    tag: "BlueprintInspectorRows".into(),
                    message: "missing advanced property toggle".into(),
                }
            })?,
            advanced_target: None,
            show_advanced: false,
            rows: KeyedFieldRows::new_stretched(container),
            current: Vec::new(),
            submitted: None,
            submitted_generation: 0,
            draft_leases: BTreeMap::new(),
            cancelled_blurs: BTreeSet::new(),
            baseline_values: BTreeMap::new(),
        })
    }

    fn field_snapshot(
        &self,
        views: &BlueprintViews,
        key: &FieldRowKey<Target>,
    ) -> Option<BlueprintInspectorSnapshot> {
        let cached = self.snapshot.as_ref()?;
        let spec = cached.fields.iter().find(|spec| spec.key == key.field)?;
        let mut snapshot = BlueprintInspectorSnapshot {
            context: cached.context,
            node: cached.node,
            fields: vec![spec.clone()],
            choices: cached
                .choices
                .iter()
                .filter(|(field, _)| *field == spec.field)
                .cloned()
                .collect(),
            pending: cached.pending.clone(),
            editable: cached.editable,
        };
        if views.presentation_suspended()
            && self
                .snapshot
                .as_ref()
                .is_some_and(|s| views.inspector_retained_target(s.context, s.node))
        {
            // Existing row-local values remain Draft input, never a refreshed
            // author snapshot or a confirmable baseline.
            snapshot.editable = false;
            return Some(snapshot);
        }
        views
            .refresh_inspector_values(&mut snapshot, &[])
            .then_some(snapshot)
    }

    pub fn work(&self) -> BlueprintInspectorWork {
        self.work
    }
    #[cfg(all(feature = "resource-mutex-test-support", not(target_arch = "wasm32")))]
    pub fn draft_observation_for_test(
        &self,
    ) -> Vec<(String, Option<BlueprintEditContext>, Option<String>)> {
        self.current
            .iter()
            .map(|key| {
                (
                    format!("{key:?}"),
                    self.draft_leases.get(key).copied(),
                    self.baseline_values.get(key).cloned(),
                )
            })
            .collect()
    }

    pub fn outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        let mut outputs = self.rows.outputs_mut();
        if let Some(draft) = &mut self.library_value_draft {
            outputs.push(draft.form.output_mut());
        }
        outputs
    }

    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        views: &BlueprintViews,
    ) -> Result<(), DeclarativeError> {
        let suspended = views.presentation_suspended();
        let retained_target = self
            .snapshot
            .as_ref()
            .is_some_and(|s| views.inspector_retained_target(s.context, s.node));
        if suspended && retained_target {
            // A transient mutex Busy is not an empty Inspector, Blur or Cancel.
            // Preserve actual rows, widgets, source and original Draft leases.
            return Ok(());
        }
        if (suspended && !retained_target) || views.presentation_invalid() {
            // Invalid owner/view/source retires local buffers, including modal
            // Drafts. Already dispatched commands remain with their original owner.
            self.cancel_error_mode_draft();
            self.cancel_library_value_draft(ui);
            self.cancel_color_draft(ui);
        }
        self.finish_cancelled_blurs(ui);
        for lease in self.draft_leases.values_mut() {
            if let Some(after) = views.inspector_acknowledged_successor(*lease) {
                *lease = after;
            }
        }
        let next_source = views.inspector_refresh(self.source.as_ref());
        let mut structure = self.structure_dirty
            || matches!(
                next_source.as_ref().map(|(_, change)| change),
                Some(BlueprintInspectorRefresh::Structure)
            )
            || next_source.is_none() != self.snapshot.is_none();
        let mut affected = match next_source.as_ref().map(|(_, change)| change) {
            Some(BlueprintInspectorRefresh::Values(fields)) => fields.clone(),
            _ => Vec::new(),
        };
        let mut snapshot = self.snapshot.take();
        if !structure && let Some(snapshot) = &mut snapshot {
            let old_pending = snapshot.pending.clone();
            if !views.refresh_inspector_values(snapshot, &affected) {
                structure = true;
            } else {
                self.work.values += affected
                    .iter()
                    .filter(|field| snapshot.fields.iter().any(|spec| spec.field == **field))
                    .count() as u64;
                if old_pending != snapshot.pending {
                    for field in old_pending
                        .as_ref()
                        .map(|(field, _)| *field)
                        .into_iter()
                        .chain(snapshot.pending.as_ref().map(|(field, _)| *field))
                    {
                        if !affected.contains(&field) {
                            affected.push(field);
                        }
                    }
                }
            }
        }
        if structure {
            snapshot = views.inspector_snapshot();
            if let Some(snapshot) = &snapshot {
                self.work.descriptors += snapshot.fields.len() as u64;
                self.work.values += snapshot.fields.len() as u64;
                self.work.choices += snapshot.choices.len() as u64;
            }
        }
        self.source = next_source.map(|(source, _)| source);
        self.structure_dirty = false;
        if snapshot.is_none()
            && (self.library_value_draft.is_some() || self.error_mode_draft.is_some())
        {
            self.sync_library_value_draft(ui, views);
            if let Some(key) = self
                .error_mode_draft
                .as_ref()
                .map(|draft| draft.key.clone())
            {
                self.sync_error_mode_row(ui, &key, None, None);
            }
            return Ok(());
        }
        let target = snapshot
            .as_ref()
            .map(|s| (s.context.project, s.context.asset, s.context.graph, s.node));
        if self
            .error_mode_draft
            .as_ref()
            .is_some_and(|draft| target.is_some_and(|target| draft.key.targets != vec![target]))
        {
            self.cancel_error_mode_draft();
        }
        if target != self.advanced_target {
            self.advanced_target = target;
            self.show_advanced = false;
        }
        let can_toggle = snapshot.is_some() && !self.has_unconfirmed_draft(ui.runtime().scene());
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.advanced_toggle, |widget| {
                let toggle = widget.as_any_mut().downcast_mut::<eui::Checkbox>().unwrap();
                toggle.set_checked(self.show_advanced);
                toggle.set_enabled(can_toggle);
            });
        if structure {
            if let Some(snapshot) = &mut snapshot {
                snapshot.fields.retain(|spec| {
                    !spec.field.is_advanced()
                        || self.show_advanced
                        || snapshot
                            .pending
                            .as_ref()
                            .is_some_and(|(field, _)| *field == spec.field)
                });
            }
            let mut desired = snapshot.as_ref().map_or_else(Vec::new, |snapshot| {
                snapshot
                    .fields
                    .iter()
                    .map(|spec| {
                        FieldRowKey::new(
                            self.container,
                            [(
                                snapshot.context.project,
                                snapshot.context.asset,
                                snapshot.context.graph,
                                snapshot.node,
                            )],
                            spec.key.clone(),
                            field_variant(spec.field, spec.editor),
                        )
                    })
                    .collect::<Vec<_>>()
            });
            // 声明变化可能使选项失效，但仍保留一条禁用行，允许明确取消原本地候选。
            if let Some(draft) = &self.error_mode_draft
                && !desired.contains(&draft.key)
            {
                desired.push(draft.key.clone());
            }
            self.work.reconciles += 1;
            self.work.rows_created += desired
                .iter()
                .filter(|key| !self.current.contains(key))
                .count() as u64;
            self.work.rows_removed += self
                .current
                .iter()
                .filter(|key| !desired.contains(key))
                .count() as u64;
            let theme = ui.theme();
            self.rows
                .reconcile(ui.runtime_mut().scene_mut(), &desired, |key| {
                    let factories = eui::WidgetFactoryRegistry::new();
                    match key.variant.as_str() {
                        "library-error-mode-v1" => {
                            LIBRARY_ERROR_MODE_ROW.with(|row| row.instantiate(&factories, &theme))
                        }
                        "library-value-v1" => {
                            LIBRARY_VALUE_ROW.with(|row| row.instantiate(&factories, &theme))
                        }
                        "library-text-v1" => {
                            LIBRARY_TEXT_ROW.with(|row| row.instantiate(&factories, &theme))
                        }
                        "library-boolean-v1" => {
                            LIBRARY_BOOLEAN_ROW.with(|row| row.instantiate(&factories, &theme))
                        }
                        "color-v1" => COLOR_ROW.with(|row| row.instantiate(&factories, &theme)),
                        "boolean-v1" => BOOLEAN_ROW.with(|row| row.instantiate(&factories, &theme)),
                        "choice-v1" | "reference-v1" => {
                            CHOICE_ROW.with(|row| row.instantiate(&factories, &theme))
                        }
                        _ => TEXT_ROW.with(|row| row.instantiate(&factories, &theme)),
                    }
                })?;
            self.current = desired;
            self.library_value_errors
                .retain(|key, _| self.current.contains(key));
            self.baseline_values
                .retain(|key, _| self.current.contains(key));
            self.draft_leases
                .retain(|key, _| self.current.contains(key));
            if self
                .submitted
                .as_ref()
                .is_some_and(|submitted| !self.current.contains(submitted))
            {
                self.submitted = None;
            }
        }
        let editable = snapshot.as_ref().is_some_and(|snapshot| snapshot.editable)
            && !self.error_mode_has_unconfirmed_draft();
        let draft_editable = snapshot.as_ref().is_some_and(|snapshot| {
            views.inspector_draft_editable(snapshot.context, snapshot.node)
        });
        let operation_reason = views.operation_reason("blueprint.property_set");
        let context_changed = editable != self.last_editable
            || draft_editable != self.last_draft_editable
            || operation_reason != self.last_operation_reason;
        self.last_editable = editable;
        self.last_draft_editable = draft_editable;
        self.last_operation_reason = operation_reason;
        if structure {
            views.set_inspector_title_widget(None);
        }
        if let Some(snapshot) = &snapshot {
            for (key, spec) in self.current.clone().iter().zip(&snapshot.fields) {
                let update_value = structure || affected.contains(&spec.field);
                if !update_value && !context_changed {
                    continue;
                }
                let row = self.rows.row(key).expect("reconciled Blueprint field");
                let label = row.id("blueprint-row-label").expect("field label");
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(label, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Label>()
                            .unwrap()
                            .set_text(if self.last_operation_reason.is_some() {
                                format!("{} · 只读", spec.label)
                            } else {
                                spec.label.to_string()
                            });
                    });
                let pending = snapshot
                    .pending
                    .as_ref()
                    .filter(|(field, _)| *field == spec.field)
                    .map(|(_, value)| value.as_str());
                let value = pending.unwrap_or(&spec.value);
                if update_value {
                    self.baseline_values.insert(key.clone(), value.to_owned());
                }
                let own_submitted = self.submitted.as_ref() == Some(key);
                let submitted = own_submitted
                    && self.submitted_generation == views.inspector_draft_generation();
                if own_submitted && pending.is_none() {
                    self.submitted = None;
                }
                if spec.field == Field::LibraryErrorMode {
                    self.sync_error_mode_row(ui, key, Some(spec), Some(&snapshot));
                    continue;
                }
                if let Some(reset) = row.id("blueprint-row-reset") {
                    let enabled = editable
                        && spec.editor != FieldEditorKind::ReadOnly
                        && views.inspector_field_has_override(
                            snapshot.context,
                            snapshot.node,
                            spec.field,
                        );
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(reset, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui::Button>()
                                .unwrap()
                                .set_enabled(enabled);
                        });
                }
                match spec.editor {
                    FieldEditorKind::AuthorValue => {
                        let error_id = row.id("blueprint-value-error").expect("compound error");
                        ui.runtime_mut()
                            .scene_mut()
                            .with_widget_mut_preserving_structure(error_id, |widget| {
                                widget
                                    .as_any_mut()
                                    .downcast_mut::<eui::Label>()
                                    .unwrap()
                                    .set_text(
                                        self.library_value_errors
                                            .get(key)
                                            .cloned()
                                            .unwrap_or_default(),
                                    );
                            });
                        let id = row.id("blueprint-row-value").expect("compound field");
                        ui.runtime_mut()
                            .scene_mut()
                            .with_widget_mut_preserving_structure(id, |widget| {
                                let button =
                                    widget.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                                if update_value {
                                    button.set_label(value);
                                }
                                button.set_enabled(editable);
                            });
                    }
                    FieldEditorKind::Boolean => {
                        let id = row.id("blueprint-row-boolean").expect("boolean field");
                        ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                            let checkbox =
                                widget.as_any_mut().downcast_mut::<eui::Checkbox>().unwrap();
                            if update_value {
                                checkbox.set_checked(value == "true");
                            }
                            checkbox.set_enabled(editable);
                        });
                    }
                    FieldEditorKind::Choice | FieldEditorKind::Reference => {
                        let id = row.id("blueprint-row-choice").expect("choice field");
                        ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                            let select = widget.as_any_mut().downcast_mut::<eui::Select>().unwrap();
                            let choices = snapshot
                                .choices
                                .iter()
                                .find(|(field, _)| *field == spec.field)
                                .map(|(_, choices)| choices.as_slice())
                                .unwrap_or(&[]);
                            if structure {
                                let options = if choices.is_empty() {
                                    crate::blueprint_surface::field_choice_options(spec.field)
                                } else {
                                    choices
                                        .iter()
                                        .map(|choice| {
                                            eui::SelectOption::new(
                                                choice.key.clone(),
                                                choice.label.clone(),
                                            )
                                        })
                                        .collect()
                                };
                                if select.options() != options.as_slice() {
                                    select.set_option_items(options);
                                }
                            }
                            if update_value {
                                let value = if spec.field == Field::PrintColor && choices.is_empty()
                                {
                                    value.to_ascii_lowercase()
                                } else {
                                    value.to_owned()
                                };
                                select.set_value(Some(&value));
                            }
                            select.set_enabled(
                                editable
                                    && (spec.editor != FieldEditorKind::Reference
                                        || !choices.is_empty()),
                            );
                        });
                    }
                    _ => {
                        let id = row.id("blueprint-row-text").expect("text field");
                        let focused = ui.runtime().scene().focused_widget() == Some(id);
                        ui.runtime_mut()
                            .scene_mut()
                            .with_widget_mut_preserving_structure(id, |widget| {
                                let input = widget
                                    .as_any_mut()
                                    .downcast_mut::<eui::TextInput>()
                                    .unwrap();
                                // 即使重放相同文字也会重置光标与选区；已提交文字保持可见，直到自己的回执结束。
                                if update_value
                                    && !input.has_pending_composition()
                                    && ((!focused && pending.is_none())
                                        || (submitted && pending.is_none()))
                                    && input.text() != value
                                {
                                    input.set_text(value);
                                }
                                input.set_read_only(
                                    !draft_editable || spec.editor == FieldEditorKind::ReadOnly,
                                );
                            });
                        if spec.field == Field::Title {
                            views.set_inspector_title_widget(Some(id));
                        }
                        if update_value && spec.editor == FieldEditorKind::Color {
                            self.sync_color_row(ui, key, value, editable);
                        }
                    }
                }
            }
            if !snapshot
                .fields
                .iter()
                .any(|spec| spec.field == Field::LibraryErrorMode)
                && let Some(key) = self
                    .error_mode_draft
                    .as_ref()
                    .map(|draft| draft.key.clone())
            {
                self.sync_error_mode_row(ui, &key, None, Some(&snapshot));
            }
        }
        self.snapshot = snapshot;
        self.sync_color_draft(ui, views);
        self.sync_library_value_draft(ui, views);
        Ok(())
    }

    /// 只取消当前聚焦的文字缓冲；已分派作者命令的待处理展示和回执仍归 BlueprintViews / ProjectSession。
    pub fn cancel_focused_draft(&mut self, ui: &mut DeclarativeUi, views: &BlueprintViews) -> bool {
        self.cancel_focused_draft_inner(ui, views, true)
    }

    /// 退役本地缓冲，但不转移内容焦点，也不取消已发送 Command。
    pub fn cancel_focused_draft_for_transition(
        &mut self,
        ui: &mut DeclarativeUi,
        views: &BlueprintViews,
    ) -> bool {
        self.cancel_focused_draft_inner(ui, views, false)
    }

    fn cancel_focused_draft_inner(
        &mut self,
        ui: &mut DeclarativeUi,
        views: &BlueprintViews,
        move_focus: bool,
    ) -> bool {
        if self.cancel_error_mode_draft() {
            // Escape/导航取消须将作者值投影回保留行，与明确 Cancel 按钮行为一致。
            let _ = self.sync(ui, views);
            return true;
        }
        if self.cancel_library_value_draft(ui) || self.cancel_color_draft(ui) {
            return true;
        }
        if ui
            .runtime()
            .scene()
            .overlay_manager()
            .focus_scopes()
            .next()
            .is_some()
        {
            return false;
        }
        let Some(source) = ui.runtime().scene().focused_widget() else {
            return false;
        };
        let Some(key) = self.rows.owner_for_widget(source).cloned() else {
            return false;
        };
        if !matches!(
            key.variant.as_str(),
            "text-v1" | "library-text-v1" | "color-v1"
        ) || !self.current.contains(&key)
        {
            return false;
        }
        let Some(snapshot) = self.field_snapshot(views, &key) else {
            return false;
        };
        if key.targets
            != vec![(
                snapshot.context.project,
                snapshot.context.asset,
                snapshot.context.graph,
                snapshot.node,
            )]
        {
            return false;
        }
        let Some(spec) = snapshot.fields.iter().find(|field| field.key == key.field) else {
            return false;
        };
        let pending = snapshot
            .pending
            .as_ref()
            .filter(|(field, _)| *field == spec.field)
            .map(|(_, value)| value.as_str());
        self.draft_leases.remove(&key);
        if pending.is_none() && self.submitted.as_ref() == Some(&key) {
            self.submitted = None;
        }
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(source, |widget| {
                let input = widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap();
                input.set_text_silent(pending.unwrap_or(&spec.value));
                input.retire_edit_session(true);
                input.clear_error();
                input.set_submit_on_blur(false);
            });
        self.cancelled_blurs.insert(source);
        if move_focus && let Some(canvas) = views.canvas_widget_id(ui.runtime().scene()) {
            ui.runtime_mut().scene_mut().request_focus(canvas);
        }
        true
    }

    /// 取消引起的焦点切换后恢复模板失焦策略。
    pub fn finish_cancelled_blurs(&mut self, ui: &mut DeclarativeUi) {
        self.cancelled_blurs.retain(|id| {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(*id, |widget| {
                    let Some(input) = widget.as_any_mut().downcast_mut::<eui::TextInput>() else {
                        return false;
                    };
                    if input.is_focused() {
                        true
                    } else {
                        input.set_submit_on_blur(true);
                        false
                    }
                })
                .unwrap_or(false)
        });
    }

    /// 仅有焦点不算作者草稿；已提交/未知命令继续保留回执。
    pub fn has_unconfirmed_draft(&self, scene: &eui::UiScene) -> bool {
        if self.error_mode_has_unconfirmed_draft()
            || self.library_value_has_unconfirmed_draft(scene)
            || self.color_has_unconfirmed_draft()
        {
            return true;
        }
        let Some(source) = scene.focused_widget() else {
            return false;
        };
        let Some(key) = self.rows.owner_for_widget(source) else {
            return false;
        };
        if !matches!(
            key.variant.as_str(),
            "text-v1" | "library-text-v1" | "color-v1"
        ) || !self.current.contains(key)
            || self.submitted.as_ref() == Some(key)
        {
            return false;
        }
        let Some(baseline) = self.baseline_values.get(key) else {
            return false;
        };
        scene
            .with_widget(source, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .is_some_and(|input| !input.preedit().is_empty() || input.text() != baseline)
            })
            .unwrap_or(false)
    }

    /// 有界语义属性输入的只读接入检查。已有模式候选可接收自己的选择/确认/取消；
    /// 改变选择（`target == None`）不能隐式丢弃任何候选。
    pub fn semantics_target_blocked_by_draft(
        &self,
        scene: &eui::UiScene,
        target: Option<WidgetId>,
        limits: eui::SemanticsLimits,
    ) -> bool {
        if self.current.len() > limits.nodes || self.submitted.is_some() {
            return true;
        }
        let owner = target.and_then(|target| self.rows.owner_for_widget(target));
        if target.is_some() && owner.is_none() {
            return true;
        }
        if self.color_draft.is_some() || self.library_value_draft.is_some() {
            return true;
        }
        if let Some(draft) = &self.error_mode_draft {
            return owner != Some(&draft.key);
        }
        let Some(source) = scene.focused_widget() else {
            return false;
        };
        let Some(key) = self.rows.owner_for_widget(source) else {
            return false;
        };
        if !matches!(
            key.variant.as_str(),
            "text-v1" | "library-text-v1" | "color-v1"
        ) || !self.current.contains(key)
        {
            return false;
        }
        let Some(baseline) = self.baseline_values.get(key) else {
            return false;
        };
        scene
            .with_widget_bounded(source, limits, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .is_some_and(|input| !input.preedit().is_empty() || input.text() != baseline)
            })
            .unwrap_or(true)
    }

    pub fn handle_action(
        &mut self,
        action: &UiAction,
        views: &BlueprintViews,
        ui: &mut DeclarativeUi,
    ) -> bool {
        if action.source == self.advanced_toggle {
            if let (UiActionKind::ValueChanged, UiActionValue::Bool(value)) =
                (&action.kind, &action.value)
                && !self.has_unconfirmed_draft(ui.runtime().scene())
            {
                self.show_advanced = *value;
                self.structure_dirty = true;
                let _ = self.sync(ui, views);
            }
            return true;
        }
        if let Some(handled) = self.handle_library_value_form_action(action, views, ui) {
            return handled;
        }
        let Some(key) = self.rows.owner_for_widget(action.source).cloned() else {
            return false;
        };
        if !self.current.contains(&key) {
            return false;
        }
        // 取消本地草稿不要求当前作者上下文可用；实际模式确认仍须通过接入检查。
        if self.handle_error_mode_cancel(action, &key, views, ui) {
            return true;
        }
        let Some(snapshot) = self.field_snapshot(views, &key) else {
            return true;
        };
        if key.targets
            != vec![(
                snapshot.context.project,
                snapshot.context.asset,
                snapshot.context.graph,
                snapshot.node,
            )]
        {
            return true;
        }
        if key.field == Field::LibraryErrorMode.key() {
            return self.handle_error_mode_action(action, &key, &snapshot, views, ui);
        }
        if self.error_mode_has_unconfirmed_draft() {
            // 即使文字事件早于模式草稿禁用其它控件而迟到，也须保留原租约；
            // 模式确认后不能把旧缓冲绑定到更新作者修订。
            if matches!(
                (&action.kind, &action.value),
                (UiActionKind::ValueChanged, UiActionValue::Text(_))
            ) {
                self.draft_leases
                    .entry(key.clone())
                    .or_insert(snapshot.context);
            }
            if let Some(draft) = &mut self.error_mode_draft {
                draft.error = Some("请先确认或取消错误模式草稿，再编辑其它字段".into());
            }
            return true;
        }
        let Some(spec) = snapshot.fields.iter().find(|spec| spec.key == key.field) else {
            return true;
        };
        // Focus transfer can repeat Submitted for the already dispatched buffer.
        // It is an ACK wait, not a second confirmation or a request to reclaim focus.
        if action.kind == UiActionKind::Submitted
            && self.submitted.as_ref() == Some(&key)
            && !self.draft_leases.contains_key(&key)
            && snapshot
                .pending
                .as_ref()
                .is_some_and(|(field, _)| *field == spec.field)
        {
            return true;
        }
        if let Some(handled) =
            self.handle_library_value_row_action(action, &key, spec, &snapshot, views, ui)
        {
            return handled;
        }
        let reset = self
            .rows
            .row(&key)
            .and_then(|row| row.id("blueprint-row-reset"));
        if reset == Some(action.source) {
            if action.kind == UiActionKind::Pressed && snapshot.editable {
                let context = self
                    .draft_leases
                    .get(&key)
                    .copied()
                    .unwrap_or(snapshot.context);
                if views
                    .reset_inspector_library_field(context, snapshot.node, spec.field)
                    .unwrap_or(false)
                {
                    self.draft_leases.remove(&key);
                    self.submitted_generation = views.inspector_draft_generation();
                    self.submitted = Some(key.clone());
                    if let Some(input) = self
                        .rows
                        .row(&key)
                        .and_then(|row| row.id("blueprint-row-text"))
                    {
                        ui.runtime_mut()
                            .scene_mut()
                            .with_widget_mut_preserving_structure(input, |widget| {
                                let input = widget
                                    .as_any_mut()
                                    .downcast_mut::<eui::TextInput>()
                                    .unwrap();
                                input.set_text_silent(&spec.value);
                                input.retire_edit_session(true);
                                input.clear_error();
                            });
                    }
                }
            }
            return true;
        }
        if let Some(handled) = self.handle_color_action(action, &key, spec, &snapshot, views, ui) {
            return handled;
        }
        if matches!(
            spec.editor,
            FieldEditorKind::Choice | FieldEditorKind::Reference
        ) && snapshot
            .choices
            .iter()
            .any(|(field, choices)| *field == spec.field && !choices.is_empty())
            && let (
                UiActionKind::SelectionChanged,
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(choice)),
                    ..
                },
            ) = (&action.kind, &action.value)
        {
            if views
                .submit_inspector_choice(
                    snapshot.context,
                    snapshot.node,
                    spec.field,
                    choice.clone(),
                )
                .unwrap_or(false)
            {
                self.submitted_generation = views.inspector_draft_generation();
                self.submitted = Some(key);
            }
            return true;
        }
        if matches!(
            spec.editor,
            FieldEditorKind::ReadOnly | FieldEditorKind::Reference
        ) {
            return true;
        }
        let value = match (&action.kind, &action.value) {
            (UiActionKind::Submitted, UiActionValue::Text(value))
                if !matches!(
                    spec.editor,
                    FieldEditorKind::Boolean | FieldEditorKind::Choice
                ) =>
            {
                value.clone()
            }
            (UiActionKind::ValueChanged, UiActionValue::Bool(value))
                if spec.editor == FieldEditorKind::Boolean =>
            {
                value.to_string()
            }
            (
                UiActionKind::SelectionChanged,
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(value)),
                    ..
                },
            ) if spec.editor == FieldEditorKind::Choice => value.clone(),
            (UiActionKind::ValueChanged, UiActionValue::Text(_)) => {
                views.advance_inspector_draft();
                if self.submitted.as_ref() == Some(&key) {
                    self.submitted = None;
                }
                self.draft_leases
                    .entry(key.clone())
                    .or_insert(snapshot.context);
                if let Some(row) = self.rows.row(&key)
                    && let Some(id) = row.id("blueprint-row-text")
                {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui::TextInput>()
                                .unwrap()
                                .clear_error();
                        });
                }
                return true;
            }
            _ => return false,
        };
        let context = if action.kind == UiActionKind::Submitted {
            // 校验或版本拒绝后，下一次 Enter/失焦不能静默为同一缓冲更换基线；
            // 只有接受或取消才退役首次本地文字编辑捕获的修订。
            *self
                .draft_leases
                .entry(key.clone())
                .or_insert(snapshot.context)
        } else {
            snapshot.context
        };
        match views.submit_inspector_field(context, snapshot.node, spec.field, value) {
            Ok(true) => {
                if action.kind == UiActionKind::Submitted {
                    if let Some(row) = self.rows.row(&key)
                        && let Some(id) = row.id("blueprint-row-text")
                    {
                        ui.runtime_mut()
                            .scene_mut()
                            .with_widget_mut_preserving_structure(id, |widget| {
                                widget
                                    .as_any_mut()
                                    .downcast_mut::<eui::TextInput>()
                                    .unwrap()
                                    .clear_error();
                            });
                    }
                    self.draft_leases.remove(&key);
                    self.submitted_generation = views.inspector_draft_generation();
                    self.submitted = Some(key);
                }
            }
            Ok(false) => {
                let reason = if views.inspector_confirmation_pending() {
                    "当前编辑仍在处理，请稍候确认"
                } else {
                    "编辑基线已变化，请取消后重新编辑"
                };
                if action.kind == UiActionKind::Submitted
                    && let Some(row) = self.rows.row(&key)
                    && let Some(id) = row.id("blueprint-row-text")
                {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui::TextInput>()
                                .unwrap()
                                .set_error(reason);
                        });
                    ui.runtime_mut().scene_mut().request_focus(id);
                }
            }
            Err(error) => {
                if action.kind == UiActionKind::Submitted
                    && let Some(row) = self.rows.row(&key)
                    && let Some(id) = row.id("blueprint-row-text")
                {
                    // 保留当前草稿与焦点，只展示校验结果。
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui::TextInput>()
                                .unwrap()
                                .set_error(error);
                        });
                    ui.runtime_mut().scene_mut().request_focus(id);
                }
            }
        }
        true
    }
}

fn variant(kind: FieldEditorKind) -> &'static str {
    match kind {
        FieldEditorKind::Color => "color-v1",
        FieldEditorKind::Boolean => "boolean-v1",
        FieldEditorKind::Choice => "choice-v1",
        FieldEditorKind::Reference => "reference-v1",
        FieldEditorKind::ReadOnly => "readonly-v1",
        _ => "text-v1",
    }
}

fn field_variant(field: Field, kind: FieldEditorKind) -> &'static str {
    if field == Field::LibraryErrorMode {
        "library-error-mode-v1"
    } else if matches!(field, Field::LibraryInput(_) | Field::LibraryParameter(_)) {
        if kind == FieldEditorKind::AuthorValue {
            "library-value-v1"
        } else if kind == FieldEditorKind::Boolean {
            "library-boolean-v1"
        } else {
            "library-text-v1"
        }
    } else {
        variant(kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint_actions::BlueprintEditContext;
    use blueprint_editor::{BlueprintEditor, NodeTemplate};
    use cell_semantics::SemanticValue;
    use eui::{FontAtlas, Theme, UiValue};
    use math::Vec2;
    use std::{collections::BTreeMap, sync::Arc};

    fn fixture() -> (
        BlueprintViews,
        DeclarativeUi,
        BlueprintInspectorRows,
        Arc<BlueprintEditor>,
        blueprint_editor::NodeId,
        BlueprintEditContext,
    ) {
        fixture_for(NodeTemplate::Boolean)
    }

    pub(super) fn fixture_for(
        template: NodeTemplate,
    ) -> (
        BlueprintViews,
        DeclarativeUi,
        BlueprintInspectorRows,
        Arc<BlueprintEditor>,
        blueprint_editor::NodeId,
        BlueprintEditContext,
    ) {
        let views = BlueprintViews::new();
        let mut factories = eui::WidgetFactoryRegistry::new();
        views.register_factories(&mut factories).unwrap();
        let xml = format!(
            "<TabView id=\"test-tabs\" selected-key=\"blueprint\">{}</TabView>",
            crate::INSPECTOR_TEMPLATE
        );
        let mut ui = DeclarativeUi::new_with_theme(
            &xml,
            crate::INSPECTOR_STYLES,
            &factories,
            BTreeMap::<String, UiValue>::new(),
            Theme::default(),
            FontAtlas::default(),
        )
        .unwrap();
        let mut graph = BlueprintEditor::new();
        let node = graph.add_node(template, Vec2::new(10., 10.));
        let graph = Arc::new(graph);
        let context = BlueprintEditContext {
            graph: crate::test_support::current_graph(&graph),
            project: ProjectId::from_bytes([1; 16]).unwrap(),
            asset: AssetId::from_bytes([2; 16]).unwrap(),
            project_revision: cell_project::ProjectRevision::new(1),
            document_revision: 1,
        };
        views.set_edit_context(Some(context), false, false);
        views.sync_author_snapshot(graph.clone(), context, Some(node), "ready".into());
        views.set_selections(&[node], Some(node));
        let mut rows = BlueprintInspectorRows::new(ui.output()).unwrap();
        rows.sync(&mut ui, &views).unwrap();
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(400., 600.), Default::default());
        (views, ui, rows, graph, node, context)
    }

    pub(super) fn control(rows: &mut BlueprintInspectorRows, field: &str, name: &str) -> WidgetId {
        let key = rows
            .current
            .iter()
            .find(|key| key.field == field)
            .unwrap()
            .clone();
        rows.rows.row(&key).unwrap().id(name).unwrap()
    }

    #[test]
    fn advanced_collapse_keeps_text_and_ime_drafts_until_explicit_cancel() {
        let (views, mut ui, mut rows, graph, node, _) = fixture_for(NodeTemplate::PrintString);
        let toggle = rows.advanced_toggle;
        rows.handle_action(
            &UiAction::new(toggle, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Bool(true)),
            &views,
            &mut ui,
        );
        let x = control(&mut rows, "position.x", "blueprint-row-text");
        ui.runtime_mut().scene_mut().request_focus(x);
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(400., 600.), Default::default());
        ui.runtime_mut().scene_mut().with_widget_mut(x, |widget| {
            let input = widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap();
            input.set_text("123");
            input.update_interaction(eui::EventState {
                focus: true,
                text_edit: Some(eui::TextEditState {
                    preedit: Some("拼音".into()),
                    ..Default::default()
                }),
                ..Default::default()
            });
        });
        rows.sync(&mut ui, &views).unwrap();
        assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
        rows.handle_action(
            &UiAction::new(toggle, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Bool(false)),
            &views,
            &mut ui,
        );
        assert!(rows.show_advanced);
        assert_eq!(rows.current.len(), 10);
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(graph.node(node).unwrap().position.x, 10.);
        assert!(rows.cancel_focused_draft(&mut ui, &views));
        assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
        rows.handle_action(
            &UiAction::new(toggle, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Bool(false)),
            &views,
            &mut ui,
        );
        assert_eq!(rows.current.len(), 7);
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn common_print_properties_stay_within_seven_and_advanced_toggle_is_view_only() {
        let (views, mut ui, mut rows, graph, node, context) =
            fixture_for(NodeTemplate::PrintString);
        assert_eq!(rows.current.len(), 7);
        assert!(rows.current.iter().all(|key| !matches!(
            key.field.as_str(),
            "position.x" | "position.y" | "print.key"
        )));
        let toggle = rows.advanced_toggle;
        assert!(
            rows.handle_action(
                &UiAction::new(toggle, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Bool(true)),
                &views,
                &mut ui
            )
        );
        assert_eq!(rows.current.len(), 10);
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(views.inspector_snapshot().unwrap().fields.len(), 10);
        assert!(
            rows.handle_action(
                &UiAction::new(toggle, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Bool(false)),
                &views,
                &mut ui
            )
        );
        assert_eq!(rows.current.len(), 7);
        assert!(views.take_edit_actions().is_empty());
        assert!(
            rows.handle_action(
                &UiAction::new(toggle, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Bool(true)),
                &views,
                &mut ui
            )
        );
        views.set_selections(&[], None);
        rows.sync(&mut ui, &views).unwrap();
        views.sync_author_snapshot(graph, context, Some(node), "ready".into());
        views.set_selections(&[node], Some(node));
        rows.sync(&mut ui, &views).unwrap();
        assert_eq!(rows.current.len(), 7);
        assert!(!rows.show_advanced);
    }

    #[test]
    fn retained_reference_selector_uses_typed_declarations_and_rejects_text_or_stale_keys() {
        use blueprint_editor::{
            AuthorValue, BlueprintDefinition, GraphDefinition, GraphTarget, PinType,
            VariableDeclaration,
        };
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        let (views, mut ui, mut rows, graph, node, original) =
            fixture_for(NodeTemplate::GetVariable);
        let mut ids = SequenceIdGenerator::new(870_000);
        let mut definition = BlueprintDefinition::new(ids.generate());
        let graph_id = ids.generate();
        definition.graphs = vec![GraphDefinition {
            locals: Vec::new(),
            id: graph_id,
            name: "main".into(),
            data: graph.to_graph_data().unwrap(),
        }];
        let variable = ids.generate();
        definition.variables = vec![VariableDeclaration {
            id: variable,
            name: "count".into(),
            data_type: PinType::Integer,
            default: AuthorValue::Integer(0),
        }];
        let context = BlueprintEditContext {
            graph: GraphTarget::Definition {
                definition: definition.id,
                graph: graph_id,
            },
            ..original
        };
        views.set_edit_context(Some(context), false, false);
        views.sync_author_snapshot(graph.clone(), context, Some(node), String::new());
        let metadata = crate::inspector_metadata::BlueprintInspectorMetadata::new(
            context,
            Arc::new(definition),
            vec![],
        )
        .unwrap();
        views.set_author_metadata(Some(metadata.clone())).unwrap();
        rows.sync(&mut ui, &views).unwrap();
        let control = control(&mut rows, "symbol", "blueprint-row-choice");
        let keys = ui
            .runtime()
            .scene()
            .with_widget(control, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::Select>()
                    .unwrap()
                    .options()
                    .iter()
                    .map(|option| (option.value().to_owned(), option.label().to_owned()))
                    .collect::<Vec<_>>()
            })
            .unwrap();
        assert_eq!(keys.len(), 2);
        let count_key = &keys.iter().find(|(_, label)| label == "count").unwrap().0;
        assert_ne!(*count_key, variable.to_string());
        assert!(
            rows.handle_action(
                &UiAction::new(control, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text(variable.to_string())),
                &views,
                &mut ui
            )
        );
        assert!(views.take_edit_actions().is_empty());
        views.set_author_metadata(None).unwrap();
        views.set_author_metadata(Some(metadata)).unwrap();
        rows.sync(&mut ui, &views).unwrap();
        let stale = UiAction::new(control, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::Text(count_key.clone())),
            },
        );
        assert!(rows.handle_action(&stale, &views, &mut ui));
        assert!(views.take_edit_actions().is_empty());
        let snapshot = views.inspector_snapshot().unwrap();
        let choice = &snapshot
            .choices
            .iter()
            .find(|(field, _)| *field == Field::Symbol)
            .unwrap()
            .1
            .iter()
            .find(|choice| choice.label == "count")
            .unwrap();
        assert!(rows.handle_action(
            &UiAction::new(control, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::Text(choice.key.clone()))
                }
            ),
            &views,
            &mut ui
        ));
        let actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].context, context);
        assert!(
            matches!(&actions[0].kind,blueprint_editor::BlueprintEditKind::SetProperty{value,..} if value==&choice.value)
        );
        assert!(matches!(
            graph.node(node).unwrap().property,
            blueprint_editor::NodeProperty::Variable(None)
        ));
    }

    #[test]
    fn focused_unchanged_text_is_not_a_draft_but_text_and_ime_are() {
        let (views, mut ui, mut rows, _, _, _) = fixture();
        let title = control(&mut rows, "title", "blueprint-row-text");
        ui.runtime_mut().scene_mut().request_focus(title);
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(400., 600.), Default::default());
        assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(title, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap()
                    .update_interaction(eui::EventState {
                        focus: true,
                        text_edit: Some(eui::TextEditState {
                            preedit: Some("拼音".into()),
                            ..Default::default()
                        }),
                        ..Default::default()
                    })
            });
        assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
        assert!(rows.cancel_focused_draft(&mut ui, &views));
        assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
        assert!(
            ui.runtime()
                .scene()
                .with_widget(title, |widget| widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .unwrap()
                    .preedit()
                    .is_empty())
                .unwrap()
        );
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(title, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap()
                    .set_text("Changed")
            });
        assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
        rows.handle_action(
            &UiAction::new(title, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("Changed".into())),
            &views,
            &mut ui,
        );
        assert!(
            !rows.has_unconfirmed_draft(ui.runtime().scene()),
            "unknown confirmed submission is not an unconfirmed buffer"
        );
    }

    #[test]
    fn display_transition_cancels_unconfirmed_text_without_requesting_content_focus() {
        let (views, mut ui, mut rows, graph, node, _) = fixture_for(NodeTemplate::Float);
        let title = control(&mut rows, "title", "blueprint-row-text");
        ui.runtime_mut().scene_mut().request_focus(title);
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(400., 600.), Default::default());
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(title, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap()
                    .set_text("Unconfirmed");
            });
        rows.handle_action(
            &UiAction::new(title, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text("Unconfirmed".into())),
            &views,
            &mut ui,
        );
        assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
        let focused = ui.runtime().scene().focused_widget();
        let window_focused = ui.runtime().scene().is_window_focused();
        let author_title = graph.node(node).unwrap().title.clone();
        assert!(rows.cancel_focused_draft_for_transition(&mut ui, &views));
        assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
        assert_eq!(ui.runtime().scene().focused_widget(), focused);
        assert_eq!(ui.runtime().scene().is_window_focused(), window_focused);
        assert_eq!(
            ui.runtime().scene().with_widget(title, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .unwrap()
                    .text()
                    .to_owned()
            }),
            Some(author_title),
        );
        assert!(views.take_edit_actions().is_empty());
        assert!(rows.draft_leases.is_empty());
    }

    #[test]
    fn cancel_unconfirmed_text_restores_author_and_suppresses_only_the_cancelled_blur() {
        let (views, mut ui, mut rows, graph, node, _) = fixture_for(NodeTemplate::Float);
        let title = control(&mut rows, "title", "blueprint-row-text");
        let other = control(&mut rows, "value", "blueprint-row-text");
        ui.runtime_mut().scene_mut().request_focus(title);
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(400., 600.), Default::default());
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(title, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap()
                    .set_text("Unconfirmed")
            });
        rows.handle_action(
            &UiAction::new(title, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text("Unconfirmed".into())),
            &views,
            &mut ui,
        );
        assert!(rows.cancel_focused_draft(&mut ui, &views));
        assert!(rows.draft_leases.is_empty());
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(title, |widget| widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .unwrap()
                    .text()
                    .to_owned())
                .unwrap(),
            graph.node(node).unwrap().title
        );
        ui.runtime_mut().scene_mut().request_focus(other);
        let frame = ui
            .runtime_mut()
            .scene_mut()
            .update(Vec2::new(400., 600.), Default::default());
        assert!(
            !frame
                .actions
                .iter()
                .any(|action| action.source == title && action.kind == UiActionKind::Submitted)
        );
        rows.finish_cancelled_blurs(&mut ui);
        assert!(rows.cancelled_blurs.is_empty());
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn cancelling_text_preserves_unknown_submission_and_late_author_delivery() {
        let (views, mut ui, mut rows, graph, node, context) = fixture();
        let title = control(&mut rows, "title", "blueprint-row-text");
        ui.runtime_mut().scene_mut().request_focus(title);
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(400., 600.), Default::default());
        rows.handle_action(
            &UiAction::new(title, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("Confirmed".into())),
            &views,
            &mut ui,
        );
        assert!(rows.cancel_focused_draft(&mut ui, &views));
        assert_eq!(
            views.inspector_snapshot().unwrap().pending,
            Some((Field::Title, "Confirmed".into()))
        );
        let edits = views.take_edit_actions();
        assert_eq!(
            edits.len(),
            1,
            "cancellation cannot drop an unknown or queued submission"
        );
        views.move_submission_result(&edits[0], true);
        assert!(rows.cancel_focused_draft(&mut ui, &views));
        assert!(views.inspector_snapshot().unwrap().pending.is_some());
        let mut delivered = (*graph).clone();
        delivered.node_mut(node).unwrap().title = "Confirmed".into();
        let after = BlueprintEditContext {
            document_revision: 2,
            project_revision: cell_project::ProjectRevision::new(2),
            ..context
        };
        views.set_edit_context(Some(after), false, false);
        views.sync_author_snapshot(Arc::new(delivered), after, Some(node), "Applied".into());
        rows.sync(&mut ui, &views).unwrap();
        assert!(views.inspector_snapshot().unwrap().pending.is_none());
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(title, |widget| widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .unwrap()
                    .text()
                    .to_owned())
                .unwrap(),
            "Confirmed"
        );
    }

    #[test]
    fn declared_title_and_boolean_use_one_author_intent_each() {
        let (views, mut ui, mut rows, graph, node, _) = fixture();
        let title = control(&mut rows, "title", "blueprint-row-text");
        let enabled = control(&mut rows, "enabled", "blueprint-row-boolean");
        assert!(views.begin_rename(ui.runtime_mut().scene_mut()));
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(400., 600.), Default::default());
        assert_eq!(ui.runtime().scene().focused_widget(), Some(title));
        assert!(
            rows.handle_action(
                &UiAction::new(title, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("Renamed".into())),
                &views,
                &mut ui,
            )
        );
        let edits = views.take_edit_actions();
        assert!(matches!(edits.as_slice(), [edit]
            if matches!(&edit.kind, blueprint_editor::BlueprintEditKind::SetProperty {
                node: target, name, value: SemanticValue::Text(value)
            } if *target == node && name == "blueprint.title" && value == "Renamed")));
        assert_eq!(
            graph.node(node).unwrap().title,
            NodeTemplate::Boolean.title()
        );
        // 第二次编辑不能越过尚未确认的作者命令。
        assert!(
            rows.handle_action(
                &UiAction::new(enabled, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Bool(false)),
                &views,
                &mut ui,
            )
        );
        assert!(views.take_edit_actions().is_empty());

        let (views, mut ui, mut rows, graph, node, _) = fixture();
        let enabled = control(&mut rows, "enabled", "blueprint-row-boolean");
        assert!(
            rows.handle_action(
                &UiAction::new(enabled, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Bool(false)),
                &views,
                &mut ui,
            )
        );
        let edits = views.take_edit_actions();
        assert!(matches!(edits.as_slice(), [edit]
            if matches!(&edit.kind, blueprint_editor::BlueprintEditKind::SetProperty {
                node: target, name, value: SemanticValue::Bool(false)
            } if *target == node && name == "blueprint.enabled")));
        assert!(graph.node(node).unwrap().enabled);
    }

    #[test]
    fn graph_switch_never_retargets_an_old_inspector_source_before_or_after_reconcile() {
        let (views, mut ui, mut rows, graph, node, a) = fixture();
        let title = control(&mut rows, "title", "blueprint-row-text");
        let b = BlueprintEditContext {
            graph: blueprint_editor::GraphTarget::Definition {
                definition: blueprint_editor::DefinitionId::from_bytes([9; 16]).unwrap(),
                graph: blueprint_editor::GraphId::from_bytes([10; 16]).unwrap(),
            },
            ..a
        };
        views.set_edit_context(Some(b), false, false);
        views.sync_author_snapshot(graph, b, Some(node), "b".into());
        let action = UiAction::new(title, UiActionKind::Submitted)
            .with_value(UiActionValue::Text("old draft".into()));
        assert!(rows.handle_action(&action, &views, &mut ui));
        assert!(views.take_edit_actions().is_empty());
        rows.sync(&mut ui, &views).unwrap();
        assert_ne!(control(&mut rows, "title", "blueprint-row-text"), title);
        assert!(!rows.handle_action(&action, &views, &mut ui));
        assert!(views.take_edit_actions().is_empty());
    }
    #[test]
    fn ordinary_author_revision_keeps_title_widget_and_edit_buffer() {
        let (views, mut ui, mut rows, graph, node, context) = fixture();
        let title = control(&mut rows, "title", "blueprint-row-text");
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(title, |widget| {
                let input = widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap();
                input.set_text("local draft");
                input.set_cursor(3);
            });
        ui.runtime_mut().scene_mut().request_focus(title);
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(400., 600.), Default::default());
        let newer = BlueprintEditContext {
            project_revision: cell_project::ProjectRevision::new(2),
            document_revision: 2,
            ..context
        };
        views.set_edit_context(Some(newer), false, false);
        views.sync_author_snapshot(graph, newer, Some(node), "updated".into());
        rows.sync(&mut ui, &views).unwrap();
        assert_eq!(control(&mut rows, "title", "blueprint-row-text"), title);
        let (text, cursor) = ui
            .runtime()
            .scene()
            .with_widget(title, |widget| {
                let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
                (input.text().to_owned(), input.cursor())
            })
            .unwrap();
        assert_eq!(text, "local draft");
        assert_eq!(cursor, 3);
    }

    #[test]
    fn real_checkbox_pointer_emits_one_field_command() {
        let (views, mut ui, mut rows, graph, node, _) = fixture();
        let checkbox = control(&mut rows, "enabled", "blueprint-row-boolean");
        let rect = ui
            .runtime()
            .scene()
            .with_widget(checkbox, |w| w.bounds())
            .unwrap();
        assert!(rect.width() > 0. && rect.height() > 0.);
        let point = (rect.min + rect.max) * 0.5;
        for kind in [eui::PointerEventKind::Down, eui::PointerEventKind::Up] {
            let frame = ui.runtime_mut().scene_mut().update(
                Vec2::new(400., 600.),
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position: point,
                        pressed: kind == eui::PointerEventKind::Down,
                        released: kind == eui::PointerEventKind::Up,
                    }),
                    pointer_pressed: kind == eui::PointerEventKind::Down,
                    ..Default::default()
                },
            );
            for action in &frame.actions {
                rows.handle_action(action, &views, &mut ui);
            }
        }
        let edits = views.take_edit_actions();
        assert!(matches!(edits.as_slice(), [edit]
            if matches!(&edit.kind, blueprint_editor::BlueprintEditKind::SetProperty {
                node: target, name, value: SemanticValue::Bool(false)
            } if *target == node && name == "blueprint.enabled")));
        assert!(graph.node(node).unwrap().enabled);
    }

    #[test]
    fn real_title_input_submits_once_after_local_text_edit() {
        let (views, mut ui, mut rows, graph, node, _) = fixture();
        assert!(views.begin_rename(ui.runtime_mut().scene_mut()));
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(400., 600.), Default::default());
        let text_frame = ui.runtime_mut().scene_mut().update_with_event(
            Vec2::new(400., 600.),
            Default::default(),
            eui::UiEventKind::Text(eui::UiTextEvent {
                text: "Renamed".into(),
            }),
        );
        for action in &text_frame.actions {
            rows.handle_action(action, &views, &mut ui);
        }
        assert!(views.take_edit_actions().is_empty());
        let submit_frame = ui.runtime_mut().scene_mut().update_with_event(
            Vec2::new(400., 600.),
            Default::default(),
            eui::UiEventKind::Key(eui::UiKeyEvent {
                key: eui::UiKey::Enter,
                repeat_count: 1,
                modifiers: Default::default(),
            }),
        );
        for action in &submit_frame.actions {
            rows.handle_action(action, &views, &mut ui);
        }
        let edits = views.take_edit_actions();
        assert!(matches!(edits.as_slice(), [edit]
            if matches!(&edit.kind, blueprint_editor::BlueprintEditKind::SetProperty {
                node: target, name, value: SemanticValue::Text(value)
            } if *target == node && name == "blueprint.title" && value == "Renamed")));
        assert_eq!(
            graph.node(node).unwrap().title,
            NodeTemplate::Boolean.title()
        );
    }

    #[test]
    fn boolean_pin_value_is_a_checkbox_and_invalid_title_is_not_submitted() {
        let (views, mut ui, mut rows, _, node, _) = fixture();
        let value = control(&mut rows, "value", "blueprint-row-boolean");
        assert!(
            rows.handle_action(
                &UiAction::new(value, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Bool(false)),
                &views,
                &mut ui,
            )
        );
        let edits = views.take_edit_actions();
        assert!(matches!(edits.as_slice(), [edit]
            if matches!(&edit.kind, blueprint_editor::BlueprintEditKind::SetProperty {
                node: target, name, value: SemanticValue::Bool(false)
            } if *target == node && name == "blueprint.value")));

        let (views, mut ui, mut rows, _, _, _) = fixture();
        let title = control(&mut rows, "title", "blueprint-row-text");
        assert!(
            rows.handle_action(
                &UiAction::new(title, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("  ".into())),
                &views,
                &mut ui,
            )
        );
        assert!(views.take_edit_actions().is_empty());
        assert!(
            ui.runtime()
                .scene()
                .with_widget(title, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::TextInput>()
                        .unwrap()
                        .error()
                        .is_some()
                })
                .unwrap()
        );
    }

    #[test]
    fn print_color_choice_is_a_declared_control() {
        let (views, mut ui, mut rows, _, node, _) = fixture_for(NodeTemplate::PrintString);
        let color = control(&mut rows, "print.color", "blueprint-row-choice");
        assert!(rows.handle_action(
            &UiAction::new(color, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 2,
                    key: Some(UiSelectionKey::Text("red".into())),
                },
            ),
            &views,
            &mut ui,
        ));
        let edits = views.take_edit_actions();
        assert!(matches!(edits.as_slice(), [edit]
            if matches!(&edit.kind, blueprint_editor::BlueprintEditKind::SetProperty {
                node: target, name, value: SemanticValue::Text(value)
            } if *target == node && name == "blueprint.text_color" && value == "red")));
    }

    #[test]
    fn text_draft_keeps_its_original_revision_and_rejects_a_late_submit() {
        let (views, mut ui, mut rows, graph, node, context) = fixture();
        let title = control(&mut rows, "title", "blueprint-row-text");
        assert!(
            rows.handle_action(
                &UiAction::new(title, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Text("local".into())),
                &views,
                &mut ui,
            )
        );
        ui.runtime_mut().scene_mut().request_focus(title);
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(400., 600.), Default::default());
        let newer = BlueprintEditContext {
            project_revision: cell_project::ProjectRevision::new(2),
            document_revision: 2,
            ..context
        };
        let mut changed = (*graph).clone();
        changed.node_mut(node).unwrap().title = "remote".into();
        views.set_edit_context(Some(newer), false, false);
        views.sync_author_snapshot(Arc::new(changed), newer, Some(node), "updated".into());
        rows.sync(&mut ui, &views).unwrap();
        assert!(
            rows.handle_action(
                &UiAction::new(title, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("local".into())),
                &views,
                &mut ui,
            )
        );
        assert!(views.take_edit_actions().is_empty());
        assert!(
            ui.runtime()
                .scene()
                .with_widget(title, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::TextInput>()
                        .unwrap()
                        .error()
                        .is_some()
                })
                .unwrap()
        );
    }

    #[test]
    fn command_context_ahead_of_author_snapshot_cannot_edit_old_fields() {
        let (views, mut ui, mut rows, _, _, context) = fixture();
        let enabled = control(&mut rows, "enabled", "blueprint-row-boolean");
        let newer = BlueprintEditContext {
            project_revision: cell_project::ProjectRevision::new(2),
            document_revision: 2,
            ..context
        };
        views.set_edit_context(Some(newer), false, false);
        assert!(!views.inspector_snapshot().unwrap().editable);
        assert!(
            rows.handle_action(
                &UiAction::new(enabled, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Bool(false)),
                &views,
                &mut ui,
            )
        );
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn theme_change_retains_field_identity_and_the_focused_text_buffer() {
        let (_, mut ui, mut rows, _, _, _) = fixture();
        let title = control(&mut rows, "title", "blueprint-row-text");
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(title, |widget| {
                let input = widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap();
                input.set_text("draft");
                input.set_cursor(2);
            });
        ui.runtime_mut().scene_mut().request_focus(title);
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(400., 600.), Default::default());
        let mut outputs = rows.outputs_mut();
        ui.set_theme_with_mounted_outputs(Theme::light(), &mut outputs)
            .unwrap();
        drop(outputs);
        let scroll = ui.output().id("blueprint-inspector-scroll").unwrap();
        assert_eq!(
            ui.runtime().scene().with_widget(scroll, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::widgets::ScrollView>()
                    .unwrap()
                    .style()
                    .background
            }),
            Some(Some(math::Color32::transparent())),
        );
        assert_eq!(control(&mut rows, "title", "blueprint-row-text"), title);
        let (text, cursor) = ui
            .runtime()
            .scene()
            .with_widget(title, |widget| {
                let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
                (input.text().to_owned(), input.cursor())
            })
            .unwrap();
        assert_eq!(text, "draft");
        assert_eq!(cursor, 2);
    }

    #[test]
    fn removed_node_row_cannot_submit_into_a_new_selection() {
        let (views, mut ui, mut rows, graph, _, context) = fixture();
        let old_title = control(&mut rows, "title", "blueprint-row-text");
        let mut updated = (*graph).clone();
        let second = updated.add_node(NodeTemplate::Float, Vec2::new(20., 20.));
        views.sync_author_snapshot(Arc::new(updated), context, Some(second), "second".into());
        views.set_selections(&[second], Some(second));
        rows.sync(&mut ui, &views).unwrap();
        assert_ne!(control(&mut rows, "title", "blueprint-row-text"), old_title);
        assert!(
            !rows.handle_action(
                &UiAction::new(old_title, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("stale".into())),
                &views,
                &mut ui,
            )
        );
        assert!(views.take_edit_actions().is_empty());
    }
}

#[cfg(test)]
#[path = "inspector_color_tests.rs"]
mod color_tests;
