//! 工作台的蓝图节点属性。结构变化重新投影字段，值变化先定位可见订阅再读取字段。
use crate::blueprint_actions::BlueprintEditContext;
use crate::blueprint_availability::InspectorEditability;
use crate::blueprint_surface::{
    BlueprintInspectorChoice, BlueprintInspectorSnapshot, BlueprintViews,
    node_inspector_domain::{NodeInspectorChange, NodeInspectorCursor, NodeInspectorFrame},
};
use blueprint_editor::inspector_schema::{Field, FieldEditorKind, FieldSpec};
use db::{AssetId, ProjectId};
use editor_ui_shared::{
    ParsedTemplate, TemplateInstance,
    inspector::{InspectorChange, InspectorController, InspectorDomain, RowKey, RowSpec, RowState},
};
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, WidgetId,
};
use eui_components::inspector::{InspectorPanel, InspectorRow};
use std::collections::{BTreeMap, BTreeSet};

#[path = "inspector_color.rs"]
mod color;
mod interaction;
#[path = "inspector_library_error_mode.rs"]
mod library_error_mode;
#[path = "inspector_library_value.rs"]
mod library_value;
mod number;
mod presentation;
mod templates;

type Target = (
    ProjectId,
    AssetId,
    blueprint_editor::GraphTarget,
    blueprint_editor::NodeId,
);
type Key = RowKey<Target>;
type MountedGroup = InspectorPanel<Key, TemplateInstance>;
const FORMULA_HINT: &str = "例如 y = ax^2 + bx + c";
const PARAMETERS_GROUP: usize = 1;
const ADVANCED_GROUP: usize = 2;
const INPUT_GROUP: usize = 3;
const MODIFIERS_GROUP: usize = 4;
const GROUP_KEYS: [&str; 5] = ["node", "parameters", "advanced", "input", "modifiers"];
const DEFAULT_EXPANDED: [bool; GROUP_KEYS.len()] = [true, true, false, true, true];
const GEOMETRY_PAIRS: [(Field, Field); 2] = [(Field::X, Field::Y), (Field::Width, Field::Height)];

fn subject(frame: &NodeInspectorFrame) -> Target {
    (
        frame.context.project,
        frame.context.asset,
        frame.context.graph,
        frame.node,
    )
}

enum Fields {
    Mounted(BTreeMap<Field, FieldSpec>),
    Changed(BlueprintViews),
}
impl InspectorDomain for Fields {
    type Key = Field;
    type Dependency = Field;
    type Value = FieldSpec;
    fn read_row(&self, field: &Field) -> Option<RowState<FieldSpec>> {
        let value = match self {
            Self::Mounted(descriptions) => descriptions.get(field)?.clone(),
            Self::Changed(views) => views.node_inspector_field(*field)?,
        };
        Some(RowState { value })
    }
}

struct Rows {
    groups: [MountedGroup; GROUP_KEYS.len()],
    group_for: BTreeMap<Key, usize>,
    // 两个数值共用一个容器，各自保留字段键、动作来源和草稿。
    second_numbers: BTreeMap<Key, (Key, WidgetId)>,
}
impl Rows {
    fn contains(&self, key: &Key) -> bool {
        self.group_for.contains_key(key) || self.second_numbers.contains_key(key)
    }
    fn row(&mut self, key: &Key) -> Option<&mut TemplateInstance> {
        let key = self.second_numbers.get(key).map_or(key, |(first, _)| first);
        self.groups[*self.group_for.get(key)?].row(key)
    }
    fn number(&mut self, key: &Key) -> Option<WidgetId> {
        if let Some((_, id)) = self.second_numbers.get(key) {
            Some(*id)
        } else {
            self.row(key)?.id("blueprint-row-number")
        }
    }
    fn owner_for_widget(&self, id: WidgetId) -> Option<&Key> {
        self.second_numbers
            .iter()
            .find_map(|(key, (_, number))| (*number == id).then_some(key))
            .or_else(|| {
                self.groups
                    .iter()
                    .find_map(|group| group.owner_for_widget(id))
            })
    }
}

/// 属性投影计数，用于验证字段读取及挂载范围。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlueprintInspectorWork {
    pub descriptors: u64,
    pub values: u64,
    pub choices: u64,
    pub reconciles: u64,
    pub rows_created: u64,
    pub rows_removed: u64,
}

struct Binding {
    key: Key,
    spec: FieldSpec,
    choices: Vec<BlueprintInspectorChoice>,
}

/// 保留属性行和本地输入草稿，由 `BlueprintViews` 排队发出作者意图。
pub struct BlueprintNodeInspector {
    rows: Rows,
    container: WidgetId,
    title: WidgetId,
    title_icon: WidgetId,
    title_icon_visible: WidgetId,
    sections: WidgetId,
    parameters: WidgetId,
    input: WidgetId,
    modifiers: WidgetId,
    group_controls: [WidgetId; GROUP_KEYS.len()],
    frame: Option<NodeInspectorFrame>,
    source: Option<NodeInspectorCursor>,
    controller: InspectorController<Fields>,
    bindings: BTreeMap<Field, Binding>,
    field_for: BTreeMap<Key, Field>,
    current: Vec<Key>,
    work: BlueprintInspectorWork,
    structure_dirty: bool,
    expanded: [bool; GROUP_KEYS.len()],
    draft_editability: InspectorEditability,
    show_permission_labels: bool,
    submitted: Option<Key>,
    submitted_generation: u64,
    draft_leases: BTreeMap<Key, BlueprintEditContext>,
    baseline_values: BTreeMap<Key, String>,
    color_draft: Option<color::ColorDraft>,
    library_value_draft: Option<library_value::LibraryValueDraft>,
    error_mode_draft: Option<library_error_mode::ErrorModeDraft>,
    library_value_errors: BTreeMap<Key, String>,
    trace: bool,
    #[cfg(test)]
    widget_writes: u64,
    #[cfg(test)]
    layout_requests: u64,
}

impl BlueprintNodeInspector {
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "BlueprintNodeInspector".into(),
                message: format!("missing {name}"),
            })
        };
        Ok(Self {
            rows: Rows {
                groups: [
                    MountedGroup::new(id("blueprint-node-fields")?),
                    MountedGroup::new(id("blueprint-parameter-fields")?),
                    MountedGroup::new(id("blueprint-advanced-fields")?),
                    MountedGroup::new(id("blueprint-input-fields")?),
                    MountedGroup::new(id("blueprint-modifier-fields")?),
                ],
                group_for: BTreeMap::new(),
                second_numbers: BTreeMap::new(),
            },
            container: id("blueprint-inspector-rows")?,
            title: id("blueprint-inspector")?,
            title_icon: id("blueprint-inspector-icon")?,
            title_icon_visible: id("blueprint-inspector-icon-visible")?,
            sections: id("blueprint-inspector-sections")?,
            parameters: id("blueprint-parameters-visible")?,
            input: id("blueprint-input-visible")?,
            modifiers: id("blueprint-modifiers-visible")?,
            group_controls: [
                id("blueprint-inspector-node")?,
                id("blueprint-inspector-parameter")?,
                id("blueprint-inspector-advanced")?,
                id("blueprint-inspector-input")?,
                id("blueprint-inspector-modifiers")?,
            ],
            frame: None,
            source: None,
            controller: Default::default(),
            bindings: Default::default(),
            field_for: Default::default(),
            current: vec![],
            work: Default::default(),
            structure_dirty: true,
            expanded: DEFAULT_EXPANDED,
            draft_editability: Default::default(),
            show_permission_labels: false,
            submitted: None,
            submitted_generation: 0,
            draft_leases: Default::default(),
            baseline_values: Default::default(),
            color_draft: None,
            library_value_draft: None,
            error_mode_draft: None,
            library_value_errors: Default::default(),
            #[cfg(test)]
            widget_writes: 0,
            #[cfg(test)]
            layout_requests: 0,
            trace: cfg!(not(target_arch = "wasm32"))
                && std::env::var_os("CELL_INSPECTOR_TRACE").as_deref()
                    == Some(std::ffi::OsStr::new("1")),
        })
    }
    pub fn work(&self) -> BlueprintInspectorWork {
        self.work
    }
    pub fn outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        let mut outputs: Vec<_> = self
            .rows
            .groups
            .iter_mut()
            .flat_map(|group| group.rows_mut().map(TemplateInstance::output_mut))
            .collect();
        if let Some(draft) = &mut self.library_value_draft {
            outputs.push(draft.form.output_mut());
        }
        outputs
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
    fn field_snapshot(
        &self,
        views: &BlueprintViews,
        key: &Key,
    ) -> Option<BlueprintInspectorSnapshot> {
        let binding = self.bindings.get(self.field_for.get(key)?)?;
        let mut frame = match views.node_inspector_frame() {
            Some(frame) => {
                // 控件动作可能先于工作台刷新抵达。即使仍选中同一节点，值和选项也绑定原挂载来源。
                let installed = self.frame.as_ref()?;
                if frame.context != installed.context
                    || !matches!(
                        views.node_inspector_change(self.source.as_ref()),
                        Some((_, NodeInspectorChange::Context))
                    )
                {
                    return None;
                }
                frame
            }
            None if views.presentation_suspended() => {
                let mut retained = self.frame.clone()?;
                if !views.inspector_retained_target(retained.context, retained.node) {
                    return None;
                }
                retained.editability = Default::default();
                retained
            }
            None => return None,
        };
        if key.targets.as_slice() != [subject(&frame)] {
            return None;
        }
        Some(BlueprintInspectorSnapshot {
            context: frame.context,
            node: frame.node,
            editable: frame.editability.property,
            position_editable: frame.editability.position,
            pending: frame.pending.take(),
            fields: vec![binding.spec.clone()],
            choices: vec![(binding.spec.field, binding.choices.clone())],
        })
    }

    fn mount(
        &mut self,
        ui: &mut DeclarativeUi,
        views: &BlueprintViews,
        frame: Option<&NodeInspectorFrame>,
        trace: &mut presentation::Updates,
    ) -> Result<(), DeclarativeError> {
        let mut grouped: [Vec<Key>; GROUP_KEYS.len()] = Default::default();
        let mut bindings = BTreeMap::new();
        let mut visible = Vec::new();
        let mut specs = Vec::new();
        let mut has_parameters = false;
        let mut has_input = false;
        let mut has_modifiers = false;
        if let Some(frame) = frame
            && let Some(snapshot) = views.inspector_snapshot()
        {
            self.work.descriptors += snapshot.fields.len() as u64;
            self.work.values += snapshot.fields.len() as u64;
            self.work.choices += snapshot.choices.len() as u64;
            let mut choices: BTreeMap<_, _> = snapshot.choices.into_iter().collect();
            for spec in snapshot.fields {
                let field = spec.field;
                let group = match field {
                    Field::Title | Field::Enabled => 0,
                    Field::InputKey => INPUT_GROUP,
                    Field::InputModifier(_) => MODIFIERS_GROUP,
                    _ if field.is_advanced() => ADVANCED_GROUP,
                    _ => PARAMETERS_GROUP,
                };
                has_parameters |= group == PARAMETERS_GROUP;
                has_input |= group == INPUT_GROUP;
                has_modifiers |= group == MODIFIERS_GROUP;
                if !self.expanded[group] {
                    continue;
                }
                let key = Key::new(
                    self.container,
                    [subject(frame)],
                    spec.key.as_ref(),
                    templates::field_variant(field, spec.editor),
                );
                if !GEOMETRY_PAIRS.iter().any(|&(_, second)| second == field) {
                    grouped[group].push(key.clone());
                }
                visible.push(key.clone());
                specs.push(RowSpec {
                    key: field,
                    dependencies: vec![field],
                });
                bindings.insert(
                    field,
                    Binding {
                        key,
                        spec,
                        choices: choices.remove(&field).unwrap_or_default(),
                    },
                );
            }
        }
        if let Some(draft) = &self.error_mode_draft
            && self.expanded[PARAMETERS_GROUP]
            && !visible.contains(&draft.key)
        {
            has_parameters = true;
            grouped[PARAMETERS_GROUP].push(draft.key.clone());
            visible.push(draft.key.clone());
        }
        let theme = ui.theme();
        for (index, keys) in grouped.iter().enumerate() {
            if self.rows.groups[index].reconcile(ui.runtime_mut().scene_mut(), keys, |key| {
                templates::build(key, &theme)
            })? {
                trace.layouts += 1;
            }
        }
        let group_for: BTreeMap<_, _> = grouped
            .iter()
            .enumerate()
            .flat_map(|(i, keys)| keys.iter().cloned().map(move |key| (key, i)))
            .collect();
        self.work.rows_created += group_for
            .keys()
            .filter(|k| !self.rows.group_for.contains_key(k))
            .count() as u64;
        self.work.rows_removed += self
            .rows
            .group_for
            .keys()
            .filter(|k| !group_for.contains_key(k))
            .count() as u64;
        self.rows.group_for = group_for;
        self.rows.second_numbers.clear();
        for (first, second) in GEOMETRY_PAIRS {
            if let Some(binding) = bindings.get(&second) {
                let first = &bindings[&first].key;
                let id = self
                    .rows
                    .row(first)
                    .and_then(|row| row.id("blueprint-row-number-second"))
                    .expect("mounted second geometry field");
                self.rows
                    .second_numbers
                    .insert(binding.key.clone(), (first.clone(), id));
            }
        }
        self.work.reconciles += 1;
        self.current = visible;
        self.bindings = bindings;
        self.field_for = self
            .bindings
            .iter()
            .map(|(field, b)| (b.key.clone(), *field))
            .collect();
        self.controller.set_rows(&specs);
        self.library_value_errors
            .retain(|key, _| self.rows.group_for.contains_key(key));
        self.baseline_values
            .retain(|key, _| self.rows.contains(key));
        self.draft_leases.retain(|key, _| self.rows.contains(key));
        self.submitted = self.submitted.take().filter(|key| self.rows.contains(key));
        let title_input = self
            .bindings
            .get(&Field::Title)
            .and_then(|b| self.rows.row(&b.key))
            .and_then(|row| row.id("blueprint-row-text"));
        views.set_inspector_title_widget(title_input);
        trace.visible(ui, self.sections, frame.is_some());
        trace.visible(ui, self.parameters, has_parameters);
        trace.visible(ui, self.input, has_input);
        trace.visible(ui, self.modifiers, has_modifiers);
        Ok(())
    }

    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        views: &BlueprintViews,
    ) -> Result<(), DeclarativeError> {
        if views.presentation_suspended()
            && self
                .frame
                .as_ref()
                .is_some_and(|f| views.inspector_retained_target(f.context, f.node))
        {
            return Ok(());
        }
        let frame = views.node_inspector_frame();
        let owner = frame.as_ref().map(subject);
        let previous_owner = self.frame.as_ref().map(subject);
        let revision_changed =
            frame.as_ref().map(|f| f.context) != self.frame.as_ref().map(|f| f.context);
        if owner != previous_owner {
            self.expanded = DEFAULT_EXPANDED;
            if owner.is_some() || views.presentation_invalid() || views.presentation_suspended() {
                self.cancel_error_mode_draft();
                self.cancel_library_value_draft(ui);
                self.cancel_color_draft(ui);
            }
        }
        for lease in self.draft_leases.values_mut() {
            if let Some(successor) = views.inspector_acknowledged_successor(*lease) {
                *lease = successor;
            }
        }
        let (cursor, change) = views
            .node_inspector_change(self.source.as_ref())
            .map_or((None, NodeInspectorChange::Context), |(cursor, change)| {
                (Some(cursor), change)
            });
        let structure = self.structure_dirty
            || owner != previous_owner
            || matches!(change, NodeInspectorChange::Structure);
        if frame.is_none()
            && (self.library_value_draft.is_some() || self.error_mode_draft.is_some())
        {
            self.sync_library_value_draft(ui, views);
            if let Some(key) = self.error_mode_draft.as_ref().map(|d| d.key.clone()) {
                self.sync_error_mode_row(ui, &key, None, None);
            }
            return Ok(());
        }
        let mut updates = presentation::Updates::new(self.trace);
        let before = self.work;
        if structure {
            self.mount(ui, views, frame.as_ref(), &mut updates)?;
        }
        let old_pending = self.frame.as_ref().and_then(|f| f.pending.as_ref());
        let pending = frame.as_ref().and_then(|f| f.pending.as_ref());
        let mut feedback = BTreeSet::new();
        if old_pending != pending {
            feedback.extend(old_pending.into_iter().chain(pending).map(|p| p.0));
        }
        // 同值确认或本帧前已完成的回执可能跳过等待状态，仍须更新原提交行的反馈。
        if let Some(field) = self
            .submitted
            .as_ref()
            .and_then(|key| self.field_for.get(key))
            && pending.is_none_or(|(active, _)| active != field)
        {
            feedback.insert(*field);
        }
        let affected = match &change {
            NodeInspectorChange::Fields(fields) => fields.as_slice(),
            _ => &[],
        };
        let mut paint = feedback;
        if structure || !affected.is_empty() {
            // 挂载复用结构投影中的字段值。增量刷新先匹配可见订阅，再读取相应字段。
            let domain = if structure {
                Fields::Mounted(
                    self.bindings
                        .iter()
                        .map(|(field, b)| (*field, b.spec.clone()))
                        .collect(),
                )
            } else {
                Fields::Changed(views.clone())
            };
            let work = self.controller.refresh(
                &domain,
                if structure {
                    InspectorChange::AllVisible
                } else {
                    InspectorChange::Fields(affected)
                },
                |field, state| {
                    if let Some(binding) = self.bindings.get_mut(field) {
                        binding.spec = state.value.clone();
                        paint.insert(*field);
                    }
                },
            );
            if !structure {
                self.work.values += work.reads as u64;
            }
        }
        // 短暂等待移动回执只影响命令准入，独立核对各行草稿权限。
        let has_mode_draft = self.error_mode_has_unconfirmed_draft();
        let draft_editability = frame
            .as_ref()
            .filter(|_| !has_mode_draft)
            .map(|f| views.inspector_draft_editability(f.context, f.node))
            .unwrap_or_default();
        let show_permission_labels = frame.is_some() && !has_mode_draft;
        if structure || self.show_permission_labels != show_permission_labels {
            paint.extend(self.bindings.keys().copied());
        } else if self.draft_editability != draft_editability {
            paint.extend(self.bindings.keys().copied().filter(|&field| {
                self.draft_editability.allows(field) != draft_editability.allows(field)
            }));
        }
        self.draft_editability = draft_editability;
        self.show_permission_labels = show_permission_labels;
        self.frame = frame;
        self.source = cursor;
        self.structure_dirty = false;
        if structure {
            let title = self
                .frame
                .as_ref()
                .map_or("请选择节点", |frame| frame.type_title);
            updates.label(ui, self.title, title, "header");
            let icon = self
                .frame
                .as_ref()
                .and_then(|frame| frame.title_icon.as_ref());
            updates.icon(ui, self.title_icon, icon);
            updates.visible(ui, self.title_icon_visible, icon.is_some());
        }
        for field in paint {
            self.present(ui, views, field, structure, &mut updates);
        }
        if !self.bindings.contains_key(&Field::LibraryErrorMode)
            && self.expanded[PARAMETERS_GROUP]
            && let Some(key) = self.error_mode_draft.as_ref().map(|d| d.key.clone())
        {
            let snapshot = views.inspector_snapshot();
            self.sync_error_mode_row(ui, &key, None, snapshot.as_ref());
        }
        self.sync_color_draft(ui);
        self.sync_library_value_draft(ui, views);
        self.update_group_interaction(
            ui.runtime_mut().scene_mut(),
            views,
            Some(self.expanded),
            &mut updates,
        );
        #[cfg(test)]
        {
            self.widget_writes += updates.widget_writes;
            self.layout_requests += updates.layouts;
        }
        if self.trace
            && (structure || revision_changed || !affected.is_empty() || updates.changed())
        {
            eprintln!(
                "CELL_INSPECTOR_TRACE target={owner:?} revision={:?} advanced={} affected={affected:?} reads={} writes={:?} mounted={} removed={} layout={} structure={structure}",
                self.frame.as_ref().map(|f| f.context.document_revision),
                self.expanded[ADVANCED_GROUP],
                self.work.values - before.values,
                updates.writes,
                self.work.rows_created - before.rows_created,
                self.work.rows_removed - before.rows_removed,
                updates.layouts
            );
        }
        Ok(())
    }

    /// 输入后只刷新分组开合资格，避免为本地草稿重读作者字段。
    pub fn sync_group_interaction(&self, scene: &mut eui::UiScene, views: &BlueprintViews) -> bool {
        let mut updates = presentation::Updates::new(false);
        // 同批前一次点击的展开事件可能尚未送给宿主，这里只改变下次点击的资格。
        self.update_group_interaction(scene, views, None, &mut updates);
        updates.changed()
    }

    fn update_group_interaction(
        &self,
        scene: &mut eui::UiScene,
        views: &BlueprintViews,
        expanded: Option<[bool; GROUP_KEYS.len()]>,
        updates: &mut presentation::Updates,
    ) {
        let can_toggle = self.frame.is_some()
            && !views.presentation_suspended()
            && !self.has_unconfirmed_draft(scene);
        for (index, key) in GROUP_KEYS.into_iter().enumerate() {
            updates.collapse(
                scene,
                self.group_controls[index],
                key,
                expanded.map(|states| states[index]),
                can_toggle,
            );
        }
    }
}

#[cfg(test)]
#[path = "inspector_color_tests.rs"]
mod color_tests;
#[cfg(test)]
#[path = "inspector_compound_tests.rs"]
mod compound_tests;
#[cfg(test)]
#[path = "inspector_library_error_mode_tests.rs"]
mod library_error_mode_tests;
#[cfg(test)]
#[path = "inspector_library_tests.rs"]
mod library_tests;
#[cfg(test)]
#[path = "inspector_property_v4_tests.rs"]
mod property_v4_tests;
#[cfg(test)]
#[path = "inspector_tests.rs"]
mod tests;
