//! Node properties in the Workbench. Only a structure change describes the selected node;
//! accepted value changes are routed to visible fields before reading their presentation.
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
    groups: [MountedGroup; 3],
    group_for: BTreeMap<Key, usize>,
}
impl Rows {
    fn row(&mut self, key: &Key) -> Option<&mut TemplateInstance> {
        self.groups[*self.group_for.get(key)?].row(key)
    }
    fn owner_for_widget(&self, id: WidgetId) -> Option<&Key> {
        self.groups
            .iter()
            .find_map(|group| group.owner_for_widget(id))
    }
}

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

/// Owns disposable row projections and temporary input. Commands are dispatched by BlueprintViews.
pub struct BlueprintNodeInspector {
    rows: Rows,
    container: WidgetId,
    title: WidgetId,
    sections: WidgetId,
    parameters: WidgetId,
    advanced_toggle: WidgetId,
    frame: Option<NodeInspectorFrame>,
    source: Option<NodeInspectorCursor>,
    controller: InspectorController<Fields>,
    bindings: BTreeMap<Field, Binding>,
    field_for: BTreeMap<Key, Field>,
    current: Vec<Key>,
    work: BlueprintInspectorWork,
    structure_dirty: bool,
    show_advanced: bool,
    draft_editability: InspectorEditability,
    show_permission_labels: bool,
    submitted: Option<Key>,
    submitted_generation: u64,
    draft_leases: BTreeMap<Key, BlueprintEditContext>,
    cancelled_blurs: BTreeSet<WidgetId>,
    baseline_values: BTreeMap<Key, String>,
    color_draft: Option<color::ColorDraft>,
    library_value_draft: Option<library_value::LibraryValueDraft>,
    error_mode_draft: Option<library_error_mode::ErrorModeDraft>,
    library_value_errors: BTreeMap<Key, String>,
    trace: bool,
    last_toggle: Option<(bool, bool)>,
    widget_writes: u64,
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
                ],
                group_for: BTreeMap::new(),
            },
            container: id("blueprint-inspector-rows")?,
            title: id("blueprint-inspector")?,
            sections: id("blueprint-inspector-sections")?,
            parameters: id("blueprint-parameters-visible")?,
            advanced_toggle: id("blueprint-inspector-advanced")?,
            frame: None,
            source: None,
            controller: Default::default(),
            bindings: Default::default(),
            field_for: Default::default(),
            current: vec![],
            work: Default::default(),
            structure_dirty: true,
            show_advanced: false,
            draft_editability: Default::default(),
            show_permission_labels: false,
            submitted: None,
            submitted_generation: 0,
            draft_leases: Default::default(),
            cancelled_blurs: Default::default(),
            baseline_values: Default::default(),
            color_draft: None,
            library_value_draft: None,
            error_mode_draft: None,
            library_value_errors: Default::default(),
            last_toggle: None,
            widget_writes: 0,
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
                // A control can emit a queued action before the next Workbench projection.
                // Its choices/value still belong to the mounted source, even for the same node.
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
        let mut grouped: [Vec<Key>; 3] = Default::default();
        let mut bindings = BTreeMap::new();
        let mut visible = Vec::new();
        let mut specs = Vec::new();
        if let Some(frame) = frame
            && let Some(snapshot) = views.inspector_snapshot()
        {
            self.work.descriptors += snapshot.fields.len() as u64;
            self.work.values += snapshot.fields.len() as u64;
            self.work.choices += snapshot.choices.len() as u64;
            let mut choices: BTreeMap<_, _> = snapshot.choices.into_iter().collect();
            for spec in snapshot.fields {
                let field = spec.field;
                if field.is_advanced() && !self.show_advanced {
                    continue;
                }
                let group = if field.is_advanced() {
                    2
                } else if matches!(field, Field::Title | Field::Enabled) {
                    0
                } else {
                    1
                };
                let key = Key::new(
                    self.container,
                    [subject(frame)],
                    spec.key.as_ref(),
                    templates::field_variant(field, spec.editor),
                );
                grouped[group].push(key.clone());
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
            && !visible.contains(&draft.key)
        {
            grouped[1].push(draft.key.clone());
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
        self.rows.group_for = grouped
            .iter()
            .enumerate()
            .flat_map(|(i, keys)| keys.iter().cloned().map(move |key| (key, i)))
            .collect();
        self.work.rows_created +=
            visible.iter().filter(|k| !self.current.contains(k)).count() as u64;
        self.work.rows_removed += self
            .current
            .iter()
            .filter(|k| !self.rows.group_for.contains_key(k))
            .count() as u64;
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
            .retain(|key, _| self.rows.group_for.contains_key(key));
        self.draft_leases
            .retain(|key, _| self.rows.group_for.contains_key(key));
        self.submitted = self
            .submitted
            .take()
            .filter(|key| self.rows.group_for.contains_key(key));
        let title_input = self
            .bindings
            .get(&Field::Title)
            .and_then(|b| self.rows.row(&b.key))
            .and_then(|row| row.id("blueprint-row-text"));
        views.set_inspector_title_widget(title_input);
        trace.visible(ui, self.sections, frame.is_some());
        trace.visible(ui, self.parameters, !grouped[1].is_empty());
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
            self.show_advanced = false;
            if owner.is_some() || views.presentation_invalid() || views.presentation_suspended() {
                self.cancel_error_mode_draft();
                self.cancel_library_value_draft(ui);
                self.cancel_color_draft(ui);
            }
        }
        self.finish_cancelled_blurs(ui);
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
        // A normalized no-op, or a reply delivered before this frame, never exposes a
        // pending transition to the panel. Finish the submitted control in either case.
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
            // A schema read already carried its typed values. Reuse it on mount; normal
            // updates enter domain code only after resolving visible field subscribers.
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
        // A transient pending move changes command admission, not the appearance of unrelated rows.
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
        }
        for field in paint {
            self.present(ui, views, field, structure, &mut updates);
        }
        if !self.bindings.contains_key(&Field::LibraryErrorMode)
            && let Some(key) = self.error_mode_draft.as_ref().map(|d| d.key.clone())
        {
            let snapshot = views.inspector_snapshot();
            self.sync_error_mode_row(ui, &key, None, snapshot.as_ref());
        }
        self.sync_color_draft(ui);
        self.sync_library_value_draft(ui, views);
        let can_toggle = self.frame.is_some() && !self.has_unconfirmed_draft(ui.runtime().scene());
        let toggle = (self.show_advanced, can_toggle);
        if self.last_toggle != Some(toggle) {
            updates.toggle(ui, self.advanced_toggle, toggle.0, toggle.1, "advanced");
            self.last_toggle = Some(toggle);
        }
        self.widget_writes += updates.widget_writes;
        self.layout_requests += updates.layouts;
        if self.trace
            && (structure || revision_changed || !affected.is_empty() || updates.changed())
        {
            eprintln!(
                "CELL_INSPECTOR_TRACE target={owner:?} revision={:?} advanced={} affected={affected:?} reads={} writes={:?} mounted={} removed={} layout={} structure={structure}",
                self.frame.as_ref().map(|f| f.context.document_revision),
                self.show_advanced,
                self.work.values - before.values,
                updates.writes,
                self.work.rows_created - before.rows_created,
                self.work.rows_removed - before.rows_removed,
                updates.layouts
            );
        }
        Ok(())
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
