//! Retained UI Inspector rows mounted in the Workbench's one UiScene.
use std::collections::BTreeMap;

use db::{AssetId, ProjectId};
use editor_ui_shared::{ParsedTemplate, field_rows::FieldRowKey};
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, WidgetId,
};
use eui_components::{
    AlignmentAxis, AlignmentChoice, AlignmentStripWidget, AnchorPresetPickerWidget,
};
use ui_editor::UiNodeId;

use crate::{
    author_view::{UiAuthorViews, UiInspectorLease},
    inspector_schema::{UiInspectorEditorKind, UiInspectorFieldSpec},
};

thread_local! {
    static TEXT: ParsedTemplate = parsed("text", include_str!("../ui/inspector_text_row.eui.xml"));
    static PADDING: ParsedTemplate = parsed("padding", include_str!("../ui/inspector_padding_row.eui.xml"));
    static MARGIN_SUMMARY: ParsedTemplate = parsed("margin-summary", include_str!("../ui/inspector_margin_summary.eui.xml"));
    static BOOLEAN: ParsedTemplate = parsed("boolean", include_str!("../ui/inspector_boolean_row.eui.xml"));
    static CHOICE: ParsedTemplate = parsed("choice", include_str!("../ui/inspector_choice_row.eui.xml"));
    static ALIGNMENT: ParsedTemplate = parsed("alignment", include_str!("../ui/inspector_alignment_row.eui.xml"));
    static ANCHOR: ParsedTemplate = parsed("anchor", include_str!("../ui/inspector_anchor_row.eui.xml"));
    static LABEL: ParsedTemplate = parsed("label", include_str!("../ui/inspector_label_row.eui.xml"));
    static TOGGLE: ParsedTemplate = parsed("toggle", include_str!("../ui/inspector_toggle_row.eui.xml"));
}

fn parsed(name: &'static str, xml: &'static str) -> ParsedTemplate {
    ParsedTemplate::parse(
        "ui",
        name,
        1,
        xml,
        include_str!("../ui/inspector_row.eui.css"),
    )
    .expect("valid UI Inspector row template")
}

type Target = (ProjectId, AssetId, UiNodeId);

#[path = "inspector_groups.rs"]
mod groups;
use groups::InspectorRowGroups;

pub struct UiInspectorRows {
    container: WidgetId,
    rows: InspectorRowGroups,
    slot_group: WidgetId,
    padding_group: WidgetId,
    slot_visible: WidgetId,
    padding_visible: WidgetId,
    current: Vec<FieldRowKey<Target>>,
    draft_leases: BTreeMap<FieldRowKey<Target>, UiInspectorLease>,
    submitted: Option<(FieldRowKey<Target>, u64, Option<String>)>,
}

impl UiInspectorRows {
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "UiInspectorRows".into(),
                message: format!("missing declared UI Inspector element: {name}"),
            })
        };
        let container = id("ui-inspector-rows")?;
        Ok(Self {
            container,
            rows: InspectorRowGroups::new(
                container,
                id("ui-inspector-slot-rows")?,
                id("ui-inspector-padding-rows")?,
                id("ui-inspector-margin-summary")?,
            ),
            slot_group: id("ui-slot-group")?,
            padding_group: id("ui-padding-group")?,
            slot_visible: id("ui-slot-visible")?,
            padding_visible: id("ui-padding-visible")?,
            current: Vec::new(),
            draft_leases: BTreeMap::new(),
            submitted: None,
        })
    }

    pub fn outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        self.rows.outputs_mut()
    }

    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        views: &UiAuthorViews,
        owner: Option<(ProjectId, AssetId)>,
    ) -> Result<(), DeclarativeError> {
        let snapshot =
            owner.and_then(|owner| views.inspector_snapshot().map(|snapshot| (owner, snapshot)));
        let desired = snapshot
            .as_ref()
            .map_or_else(Vec::new, |((project, asset), snapshot)| {
                snapshot
                    .fields
                    .iter()
                    .filter(|field| field.key != "slot.section")
                    .map(|field| {
                        let targets = if snapshot.selected_nodes.is_empty() {
                            vec![snapshot.selected]
                        } else {
                            snapshot.selected_nodes.clone()
                        };
                        FieldRowKey::new(
                            self.container,
                            targets.into_iter().map(|node| (*project, *asset, node)),
                            &field.key,
                            variant(field),
                        )
                    })
                    .collect::<Vec<_>>()
            });
        let theme = ui.theme();
        self.rows
            .reconcile(ui.runtime_mut().scene_mut(), &desired, |key| {
                let mut factories = eui::WidgetFactoryRegistry::new();
                eui_components::register_declarative_factories(&mut factories)?;
                match key.variant.as_str() {
                    "boolean-v1" => BOOLEAN.with(|row| row.instantiate(&factories, &theme)),
                    "choice-v1" => CHOICE.with(|row| row.instantiate(&factories, &theme)),
                    "alignment-v1" => ALIGNMENT.with(|row| row.instantiate(&factories, &theme)),
                    "anchor-v1" => ANCHOR.with(|row| row.instantiate(&factories, &theme)),
                    "toggle-v1" => TOGGLE.with(|row| row.instantiate(&factories, &theme)),
                    "label-v1" => LABEL.with(|row| row.instantiate(&factories, &theme)),
                    _ if key.field == "slot.item.margin" => {
                        MARGIN_SUMMARY.with(|row| row.instantiate(&factories, &theme))
                    }
                    _ if key.field.starts_with("slot.item.margin.") => {
                        PADDING.with(|row| row.instantiate(&factories, &theme))
                    }
                    _ => TEXT.with(|row| row.instantiate(&factories, &theme)),
                }
            })?;
        self.current = desired;
        self.draft_leases
            .retain(|key, _| self.current.contains(key));
        if self
            .submitted
            .as_ref()
            .is_some_and(|(key, _, _)| !self.current.contains(key))
        {
            self.submitted = None;
        }
        views.set_inspector_title_widget(None);
        let fields = snapshot
            .as_ref()
            .map(|(_, snapshot)| snapshot.fields.as_slice())
            .unwrap_or(&[]);
        let heading = fields.iter().find(|field| field.key == "slot.section");
        for (id, visible) in [
            (self.slot_visible, heading.is_some()),
            (
                self.padding_visible,
                fields
                    .iter()
                    .any(|field| field.key.starts_with("slot.item.margin.")),
            ),
        ] {
            let visibility = if visible {
                eui::WidgetVisibility::Visible
            } else {
                eui::WidgetVisibility::Collapsed
            };
            if ui
                .runtime()
                .scene()
                .with_widget(id, |widget| widget.visibility())
                != Some(visibility)
            {
                ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Visibility>()
                        .unwrap()
                        .set_visibility(visibility);
                });
            }
        }
        if let Some(heading) = heading {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(self.slot_group, |widget| {
                    let group = widget.as_any_mut().downcast_mut::<eui::Collapse>().unwrap();
                    if group
                        .item("slot")
                        .is_some_and(|item| item.label() != heading.label)
                    {
                        group.item_mut("slot").unwrap().set_label(&heading.label);
                    }
                });
        }
        if let Some((_, snapshot)) = snapshot {
            for (key, spec) in self.current.iter().zip(
                snapshot
                    .fields
                    .iter()
                    .filter(|field| field.key != "slot.section"),
            ) {
                let row = self.rows.row(key).expect("reconciled UI Inspector field");
                let editing = snapshot.editable
                    && spec.editor != UiInspectorEditorKind::ReadOnly
                    && spec.editor != UiInspectorEditorKind::Heading;
                if let Some(id) = row.id("ui-row-label") {
                    let text = if matches!(
                        spec.editor,
                        UiInspectorEditorKind::ReadOnly | UiInspectorEditorKind::Heading
                    ) {
                        if spec.value.is_empty() {
                            spec.label.clone()
                        } else {
                            format!("{}   {}", spec.label, spec.value)
                        }
                    } else {
                        spec.label.clone()
                    };
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui::Label>()
                                .unwrap()
                                .set_text(text);
                        });
                }
                match key.variant.as_str() {
                    "boolean-v1" => {
                        let id = row.id("ui-row-boolean").expect("boolean control");
                        ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                            let checkbox =
                                widget.as_any_mut().downcast_mut::<eui::Checkbox>().unwrap();
                            checkbox.set_checked(spec.value == "true");
                            checkbox.set_enabled(editing);
                        });
                    }
                    "choice-v1" => {
                        let id = row.id("ui-row-choice").expect("choice control");
                        ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                            let select = widget.as_any_mut().downcast_mut::<eui::Select>().unwrap();
                            if select.options().is_empty() {
                                select.set_option_items(choices(spec));
                            }
                            select.set_value(Some(&spec.value));
                            select.set_enabled(editing);
                        });
                    }
                    "alignment-v1" => {
                        let id = row.id("ui-row-alignment").expect("alignment control");
                        ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                            let align = widget
                                .as_any_mut()
                                .downcast_mut::<AlignmentStripWidget>()
                                .unwrap();
                            align.set_axis(alignment_axis(&spec.key));
                            align.set_selected(AlignmentChoice::parse(&spec.value));
                            align.set_enabled(editing);
                        });
                    }
                    "anchor-v1" => {
                        let id = row.id("ui-row-anchor").expect("anchor control");
                        ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                            let picker = widget
                                .as_any_mut()
                                .downcast_mut::<AnchorPresetPickerWidget>()
                                .unwrap();
                            picker.set_value(&spec.value);
                            picker.set_enabled(editing);
                        });
                    }
                    "toggle-v1" => {
                        let id = row.id("ui-row-toggle").expect("toggle control");
                        ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                            let button = widget.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                            button.set_label(format!("{}   {}", spec.label, spec.value));
                            button.set_enabled(editing);
                        });
                    }
                    "label-v1" => {}
                    _ => {
                        let id = row.id("ui-row-text").expect("text control");
                        let focused = ui.runtime().scene().focused_widget() == Some(id);
                        // Escape, lost window focus and an unfinished IME composition do not
                        // produce a Submitted action. Their transient text must not survive
                        // a later row reconciliation as if it were an accepted edit.
                        let pending = self
                            .submitted
                            .as_ref()
                            .is_some_and(|(item, _, _)| item == key);
                        if !focused && !pending {
                            self.draft_leases.remove(key);
                        }
                        let settled = self.submitted.as_ref().is_some_and(
                            |(submitted, revision, baseline_error)| {
                                submitted == key
                                    && (snapshot.revision != *revision
                                        || (!snapshot.busy
                                            && snapshot.error.is_some()
                                            && snapshot.error != *baseline_error))
                            },
                        );
                        ui.runtime_mut()
                            .scene_mut()
                            .with_widget_mut_preserving_structure(id, |widget| {
                                let input = widget
                                    .as_any_mut()
                                    .downcast_mut::<eui::TextInput>()
                                    .unwrap();
                                let display = if spec.value == "多个值" {
                                    ""
                                } else {
                                    &spec.value
                                };
                                input.set_placeholder(if spec.value == "多个值" {
                                    "多个值"
                                } else if spec.key == "slot.item.margin" {
                                    "单值或左,上,右,下"
                                } else {
                                    ""
                                });
                                if ((!focused && !self.draft_leases.contains_key(key) && !pending)
                                    || settled)
                                    && input.text() != display
                                {
                                    input.set_text(display);
                                }
                                input.set_read_only(!editing);
                            });
                        if spec.key == "widget.name" {
                            views.set_inspector_title_widget(Some(id));
                        }
                        if settled {
                            self.submitted = None;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub fn handle_action(
        &mut self,
        action: &UiAction,
        views: &UiAuthorViews,
        ui: &mut DeclarativeUi,
    ) -> bool {
        if action.source == self.slot_group || action.source == self.padding_group {
            return true;
        }
        let Some(key) = self.rows.owner_for_widget(action.source).cloned() else {
            return false;
        };
        if !self.current.contains(&key) {
            return false;
        }
        let Some(snapshot) = views.inspector_snapshot() else {
            return true;
        };
        let Some(spec) = snapshot.fields.iter().find(|field| field.key == key.field) else {
            return true;
        };
        let value = match (&action.kind, &action.value) {
            (UiActionKind::Submitted, UiActionValue::Text(value)) if key.variant == "text-v1" => {
                value.clone()
            }
            (UiActionKind::ValueChanged, UiActionValue::Text(_)) if key.variant == "text-v1" => {
                self.draft_leases
                    .entry(key.clone())
                    .or_insert_with(|| lease(&snapshot));
                if let Some(id) = self.rows.row(&key).and_then(|row| row.id("ui-row-text")) {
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
            (UiActionKind::ValueChanged, UiActionValue::Bool(value))
                if key.variant == "boolean-v1" =>
            {
                value.to_string()
            }
            (
                UiActionKind::SelectionChanged,
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(value)),
                    ..
                },
            ) if key.variant == "choice-v1" => value.clone(),
            (UiActionKind::SelectionChanged, UiActionValue::Text(value))
                if matches!(key.variant.as_str(), "alignment-v1" | "anchor-v1") =>
            {
                value.clone()
            }
            (UiActionKind::Activated, _) if key.variant == "toggle-v1" => String::new(),
            _ => return false,
        };
        // Enter followed by blur must not submit the already confirmed value again.
        // Besides redundant history, that would put the host into Busy just as the
        // user clicks the next Inspector control.
        if action.kind == UiActionKind::Submitted && value.trim() == spec.value.trim() {
            self.draft_leases.remove(&key);
            return true;
        }
        let frozen = if action.kind == UiActionKind::Submitted {
            self.draft_leases
                .remove(&key)
                .unwrap_or_else(|| lease(&snapshot))
        } else {
            lease(&snapshot)
        };
        match views.submit_inspector_field(frozen, &spec.key, &value) {
            Ok(true) if action.kind == UiActionKind::Submitted => {
                self.submitted = Some((key, snapshot.revision, snapshot.error.clone()));
            }
            Ok(false) | Err(_) if action.kind == UiActionKind::Submitted => {
                let error = if views
                    .inspector_snapshot()
                    .is_some_and(|current| current.revision != snapshot.revision)
                {
                    "编辑基线已变化，请重新确认".to_owned()
                } else if spec.key == "slot.item.margin" {
                    "请输入一个数或左、上、右、下四个逗号分隔的数；原值未变".to_owned()
                } else {
                    "字段格式或目标无效；原值未变".to_owned()
                };
                if let Some(id) = self.rows.row(&key).and_then(|row| row.id("ui-row-text")) {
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
            _ => {}
        }
        true
    }
}

fn lease(snapshot: &crate::author_view::UiInspectorSnapshot) -> UiInspectorLease {
    UiInspectorLease {
        revision: snapshot.revision,
        selected: snapshot.selected,
        selected_nodes: snapshot.selected_nodes.clone(),
        geometry: snapshot.geometry,
    }
}

fn variant(field: &UiInspectorFieldSpec) -> &'static str {
    if field.value == "多个值" && field.editor == UiInspectorEditorKind::Boolean {
        return "choice-v1";
    }
    match field.editor {
        UiInspectorEditorKind::Boolean => "boolean-v1",
        UiInspectorEditorKind::Alignment => "alignment-v1",
        UiInspectorEditorKind::AnchorPreset => "anchor-v1",
        UiInspectorEditorKind::DockRegion | UiInspectorEditorKind::Unit => "choice-v1",
        UiInspectorEditorKind::Toggle => "toggle-v1",
        UiInspectorEditorKind::ReadOnly | UiInspectorEditorKind::Heading => "label-v1",
        _ => "text-v1",
    }
}

fn alignment_axis(key: &str) -> AlignmentAxis {
    if key.ends_with("vertical") {
        AlignmentAxis::Vertical
    } else if key.ends_with("cross_align") {
        AlignmentAxis::Cross
    } else {
        AlignmentAxis::Horizontal
    }
}

fn choices(field: &UiInspectorFieldSpec) -> Vec<eui::SelectOption> {
    let values: &[&str] = match field.editor {
        UiInspectorEditorKind::Boolean => &["true", "false"],
        UiInspectorEditorKind::DockRegion => &["Top", "Bottom", "Left", "Right", "Center"],
        UiInspectorEditorKind::Unit => &["px", "%", "Auto"],
        _ => &[],
    };
    values
        .iter()
        .map(|value| eui::SelectOption::new(*value, *value))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{FontAtlas, Theme, UiValue};
    use math::Vec2;
    use std::{collections::BTreeMap, sync::Arc};
    use ui_editor::layout_document::{
        ChildLink, LayoutDocument, StoredAlign, StoredItemLayout, StoredSlot, UiLayoutNode,
    };

    fn fixture(
        parent_tag: &str,
    ) -> (
        UiAuthorViews,
        DeclarativeUi,
        UiInspectorRows,
        Arc<LayoutDocument>,
        UiNodeId,
        (ProjectId, AssetId),
    ) {
        let views = UiAuthorViews::new();
        let mut document = LayoutDocument::new("Inspector", UiLayoutNode::new(parent_tag));
        let button = UiLayoutNode::new("Button");
        let node = button.id;
        document.nodes.insert(node, button);
        let slot = match parent_tag {
            "AnchorPanel" => StoredSlot::from(eui::layout::AnchorSlot::default()),
            _ => StoredSlot::Overlay {
                item: StoredItemLayout::default(),
                horizontal: StoredAlign::Start,
                vertical: StoredAlign::Start,
            },
        };
        document
            .nodes
            .get_mut(&document.root)
            .unwrap()
            .children
            .push(ChildLink { child: node, slot });
        let document = Arc::new(document);
        views.set_document(Some(document.clone()), 7);
        views.set_selection(Some(node));
        let mut factories = eui::WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories).unwrap();
        views.register_factories(&mut factories).unwrap();
        let xml = format!(
            "<TabView selected-key=\"ui\">{}</TabView>",
            crate::INSPECTOR_TEMPLATE
        );
        let mut ui = DeclarativeUi::new_with_theme(
            &xml,
            crate::INSPECTOR_STYLES,
            &factories,
            BTreeMap::<String, UiValue>::new(),
            Theme::dark(),
            FontAtlas::default(),
        )
        .unwrap();
        let mut rows = UiInspectorRows::new(ui.output()).unwrap();
        let owner = (
            ProjectId::from_bytes([1; 16]).unwrap(),
            AssetId::from_bytes([2; 16]).unwrap(),
        );
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(360., 600.), Default::default());
        (views, ui, rows, document, node, owner)
    }

    fn control(rows: &mut UiInspectorRows, field: &str, name: &str) -> WidgetId {
        let key = rows
            .current
            .iter()
            .find(|key| key.field == field)
            .unwrap()
            .clone();
        rows.rows.row(&key).unwrap().id(name).unwrap()
    }

    #[test]
    fn declared_visibility_and_alignment_emit_one_revision_bound_intent() {
        let (views, mut ui, mut rows, original, node, _) = fixture("OverlayPanel");
        let visible = control(&mut rows, "widget.visible", "ui-row-boolean");
        assert!(
            rows.handle_action(
                &UiAction::new(visible, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Bool(false)),
                &views,
                &mut ui,
            )
        );
        let actions = views.drain_actions();
        assert!(
            matches!(actions.as_slice(), [crate::author_view::UiAuthorAction::SetProperty {
            node: target, revision: 7, property, value: cell_semantics::SemanticValue::Bool(false)
        }] if *target == node && property == "visible")
        );
        assert!(original.nodes[&node].visible);
        let alignment = control(&mut rows, "slot.overlay.horizontal", "ui-row-alignment");
        assert!(
            rows.handle_action(
                &UiAction::new(alignment, UiActionKind::SelectionChanged)
                    .with_value(UiActionValue::Text("End".into())),
                &views,
                &mut ui,
            )
        );
        let actions = views.drain_actions();
        assert!(
            matches!(actions.as_slice(), [crate::author_view::UiAuthorAction::SetSlots {
            edits, revision: 7, generation: None
        }] if matches!(edits.as_slice(), [(target, StoredSlot::Overlay {
            horizontal: StoredAlign::End, vertical: StoredAlign::Start, ..
        })] if *target == node))
        );
        assert!(matches!(
            original.layout(node),
            Some(StoredSlot::Overlay {
                horizontal: StoredAlign::Start,
                ..
            })
        ));
    }

    #[test]
    fn text_edit_uses_frozen_revision_and_does_not_mutate_author_document() {
        let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.name", "ui-row-text");
        ui.runtime_mut().scene_mut().request_focus(input);
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(360., 600.), Default::default());
        assert!(
            rows.handle_action(
                &UiAction::new(input, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Text("Draft".into())),
                &views,
                &mut ui,
            )
        );
        assert!(views.drain_actions().is_empty());
        let original_name = original.nodes[&node].name.clone();

        // The field is kept while the editor is focused, but an intervening
        // author revision invalidates the lease established at first input.
        let next = (*original).clone();
        views.set_document(Some(Arc::new(next)), 8);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert!(
            rows.handle_action(
                &UiAction::new(input, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("Draft".into())),
                &views,
                &mut ui,
            )
        );
        assert!(views.drain_actions().is_empty());
        assert_eq!(original.nodes[&node].name, original_name);
    }

    #[test]
    fn readonly_and_selection_change_reject_stale_field_actions() {
        let (views, mut ui, mut rows, _, node, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.name", "ui-row-text");
        views.set_read_only(true);
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert!(
            rows.handle_action(
                &UiAction::new(input, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("Forbidden".into())),
                &views,
                &mut ui,
            )
        );
        assert!(views.drain_actions().is_empty());
        views.set_read_only(false);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let previous = input;
        views.set_selection(None);
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert!(
            !rows.handle_action(
                &UiAction::new(previous, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("Stale".into())),
                &views,
                &mut ui,
            )
        );
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn stable_field_identity_survives_revision_and_releases_on_new_target() {
        let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.name", "ui-row-text");
        let mut updated = (*original).clone();
        updated.nodes.get_mut(&node).unwrap().name = "Updated".into();
        views.set_document(Some(Arc::new(updated)), 8);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(control(&mut rows, "widget.name", "ui-row-text"), input);
        assert_eq!(
            ui.runtime().scene().with_widget(input, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned()),
            Some("Updated".into())
        );
        views.set_selection(Some(original.root));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_ne!(control(&mut rows, "widget.name", "ui-row-text"), input);
    }

    #[test]
    fn mixed_slot_values_commit_as_one_atomic_batch_and_invalid_text_is_rejected() {
        let (views, mut ui, mut rows, original, first, owner) = fixture("OverlayPanel");
        let mut document = (*original).clone();
        let second = UiLayoutNode::new("Button");
        let second_id = second.id;
        document.nodes.insert(second_id, second);
        document
            .nodes
            .get_mut(&document.root)
            .unwrap()
            .children
            .push(ChildLink {
                child: second_id,
                slot: StoredSlot::Overlay {
                    item: StoredItemLayout {
                        width: ui_editor::layout_document::StoredLength::Pixels(42.),
                        ..Default::default()
                    },
                    horizontal: StoredAlign::End,
                    vertical: StoredAlign::Center,
                },
            });
        let document = Arc::new(document);
        views.set_document(Some(document.clone()), 12);
        views.set_selections(Some(first), vec![first, second_id]);
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let input = control(&mut rows, "slot.item.width", "ui-row-text");
        assert!(
            rows.handle_action(
                &UiAction::new(input, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("60px".into())),
                &views,
                &mut ui,
            )
        );
        let actions = views.drain_actions();
        let [
            crate::author_view::UiAuthorAction::SetSlots {
                edits,
                revision: 12,
                generation: None,
            },
        ] = actions.as_slice()
        else {
            panic!("{actions:?}");
        };
        assert_eq!(edits.len(), 2);
        for (id, slot) in edits {
            assert_eq!(
                Some(*slot),
                document
                    .layout(*id)
                    .and_then(|old| ui_editor::slot_inspector::parse_slot_field(
                        *old,
                        "item.width",
                        "60px"
                    ))
            );
        }
        assert!(
            rows.handle_action(
                &UiAction::new(input, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("NaN".into())),
                &views,
                &mut ui,
            )
        );
        assert!(views.drain_actions().is_empty());
        assert_eq!(document.layout(first), original.layout(first));
    }

    #[test]
    fn grid_attribute_text_uses_existing_property_command() {
        let (views, mut ui, mut rows, _, _, owner) = fixture("GridPanel");
        let root = views.inspector_snapshot().unwrap().root;
        views.set_selection(Some(root));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let input = control(&mut rows, "container.cell_size", "ui-row-text");
        assert!(
            rows.handle_action(
                &UiAction::new(input, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("140 75".into())),
                &views,
                &mut ui,
            )
        );
        assert!(
            matches!(views.drain_actions().as_slice(), [crate::author_view::UiAuthorAction::SetProperty { node, revision: 7, property, value: cell_semantics::SemanticValue::Text(value) }] if *node == root && property == "attribute.cell-size" && value == "140 75")
        );
        assert!(
            rows.handle_action(
                &UiAction::new(input, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("NaN 4".into())),
                &views,
                &mut ui,
            )
        );
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn mounted_text_input_accepts_ime_text_and_commits_once() {
        let (views, mut ui, mut rows, _, node, _) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.name", "ui-row-text");
        let size = Vec2::new(360., 600.);
        ui.runtime_mut().scene_mut().request_focus(input);
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert!(views.has_active_edit(ui.runtime().scene()));
        let initial = ui
            .runtime()
            .scene()
            .with_widget(input, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .unwrap()
                    .text()
                    .to_owned()
            })
            .unwrap();
        let frame = ui.runtime_mut().scene_mut().update(
            size,
            eui::UiInput {
                text_edit: Some(eui::TextEditState {
                    insert: Some("世界".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        for action in &frame.actions {
            rows.handle_action(action, &views, &mut ui);
        }
        assert!(views.drain_actions().is_empty());
        let frame = ui.runtime_mut().scene_mut().update(
            size,
            eui::UiInput {
                text_edit: Some(eui::TextEditState {
                    submit: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        for action in &frame.actions {
            rows.handle_action(action, &views, &mut ui);
        }
        let actions = views.drain_actions();
        assert!(
            matches!(actions.as_slice(), [crate::author_view::UiAuthorAction::SetProperty {
            node: target, revision: 7, property, value: cell_semantics::SemanticValue::Text(value)
        }] if *target == node && property == "name" && value == &format!("{initial}世界"))
        );
    }

    #[test]
    fn unchanged_margin_submission_does_not_start_another_command() {
        let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
        let input = control(&mut rows, "slot.item.margin", "ui-row-text");
        rows.handle_action(
            &UiAction::new(input, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("0".into())),
            &views,
            &mut ui,
        );
        assert!(views.drain_actions().is_empty());
        assert!(rows.submitted.is_none());
    }

    #[test]
    fn pending_margin_text_waits_for_author_receipt_despite_an_existing_warning() {
        let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
        views.set_error(Some("Existing preview warning".into()));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let input = control(&mut rows, "slot.item.margin", "ui-row-text");
        ui.runtime_mut().scene_mut().request_focus(input);
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(360., 600.), Default::default());
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(input, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap()
                    .set_text("4")
            });
        rows.handle_action(
            &UiAction::new(input, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("4".into())),
            &views,
            &mut ui,
        );
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(
            ui.runtime().scene().with_widget(input, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned()),
            Some("4".into())
        );
        views.set_busy(true);
        views.set_error(Some("编辑 UI…".into()));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(
            ui.runtime().scene().with_widget(input, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned()),
            Some("4".into())
        );
        assert!(
            rows.submitted.is_some(),
            "progress is not a completion receipt"
        );
        views.set_busy(false);
        views.set_error(None);
        let actions = views.drain_actions();
        let [crate::author_view::UiAuthorAction::SetSlots { edits, .. }] = actions.as_slice()
        else {
            panic!("expected aggregate intent")
        };
        let mut next = (*document).clone();
        next.nodes.get_mut(&next.root).unwrap().children[0].slot = edits[0].1;
        views.set_document(Some(Arc::new(next)), 8);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(
            ui.runtime().scene().with_widget(input, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned()),
            Some("4".into())
        );
        assert!(rows.submitted.is_none());
    }

    #[test]
    fn margin_header_edits_while_folded_without_toggling_and_uses_one_slot_intent() {
        let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "slot.item.margin", "ui-row-text");
        let bounds = ui
            .runtime()
            .scene()
            .with_widget(input, |widget| widget.bounds())
            .unwrap();
        let position = (bounds.min + bounds.max) * 0.5;
        for pressed in [true, false] {
            ui.runtime_mut().scene_mut().update(
                math::Vec2::new(360., 600.),
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position,
                        pressed,
                        released: !pressed,
                    }),
                    pointer_pressed: pressed,
                    ..Default::default()
                },
            );
        }
        assert_eq!(ui.runtime().scene().focused_widget(), Some(input));
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(rows.padding_group, |widget| widget
                    .as_any()
                    .downcast_ref::<eui::Collapse>()
                    .unwrap()
                    .item("padding")
                    .unwrap()
                    .is_expanded()),
            Some(false)
        );
        rows.handle_action(
            &UiAction::new(input, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text("1,2,3,4".into())),
            &views,
            &mut ui,
        );
        assert!(views.drain_actions().is_empty());
        rows.handle_action(
            &UiAction::new(input, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("1,2,3,4".into())),
            &views,
            &mut ui,
        );
        let actions = views.drain_actions();
        let [
            crate::author_view::UiAuthorAction::SetSlots {
                edits, revision: 7, ..
            },
        ] = actions.as_slice()
        else {
            panic!("expected one aggregate Slot intent")
        };
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].1.item().unwrap().margin, [1., 2., 3., 4.]);
        assert_eq!(
            document.layout(node).unwrap().item().unwrap().margin,
            [0.; 4]
        );
        let mut next = (*document).clone();
        next.nodes.get_mut(&next.root).unwrap().children[0].slot = edits[0].1;
        views.set_document(Some(Arc::new(next)), 8);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(control(&mut rows, "slot.item.margin", "ui-row-text"), input);
        assert_eq!(
            ui.runtime().scene().with_widget(input, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned()),
            Some("1, 2, 3, 4".into())
        );
    }

    #[test]
    fn folding_slot_and_padding_retains_inputs_and_does_not_edit_the_document() {
        use eui::WidgetVisibility;
        let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "slot.item.margin.left", "ui-row-text");
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(rows.padding_group, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Collapse>()
                    .unwrap()
                    .set_expanded("padding", true);
            });
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(rows.slot_group, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Collapse>()
                    .unwrap()
                    .set_expanded("slot", false);
            });
        views.set_document(Some(document.clone()), 8);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(
            control(&mut rows, "slot.item.margin.left", "ui-row-text"),
            input
        );
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(rows.slot_group, |widget| widget
                    .as_any()
                    .downcast_ref::<eui::Collapse>()
                    .unwrap()
                    .item("slot")
                    .unwrap()
                    .is_expanded()),
            Some(false)
        );
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(rows.padding_group, |widget| widget
                    .as_any()
                    .downcast_ref::<eui::Collapse>()
                    .unwrap()
                    .item("padding")
                    .unwrap()
                    .is_expanded()),
            Some(true)
        );
        assert!(views.drain_actions().is_empty());
        views.set_selection(Some(document.root));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(rows.slot_visible, |widget| widget.visibility()),
            Some(WidgetVisibility::Collapsed)
        );
    }

    #[test]
    fn mounted_anchor_preset_uses_geometry_lease_and_keeps_author_immutable() {
        let (views, mut ui, mut rows, document, node, _) = fixture("AnchorPanel");
        let picker = control(&mut rows, "anchor.preset", "ui-row-anchor");
        assert_eq!(
            ui.runtime().scene().with_widget(picker, |widget| widget
                .as_any()
                .downcast_ref::<AnchorPresetPickerWidget>()
                .unwrap()
                .value()
                .to_owned()),
            Some("左上".into())
        );
        let before = *document.layout(node).unwrap();
        assert!(
            rows.handle_action(
                &UiAction::new(picker, UiActionKind::SelectionChanged)
                    .with_value(UiActionValue::Text("居中".into())),
                &views,
                &mut ui,
            )
        );
        let actions = views.drain_actions();
        assert!(
            matches!(actions.as_slice(), [crate::author_view::UiAuthorAction::SetSlots {
            edits, revision: 7, generation: Some(_)
        }] if edits.len() == 1 && edits[0].0 == node)
        );
        assert_eq!(*document.layout(node).unwrap(), before);
    }

    #[test]
    fn focused_row_keeps_cursor_and_ime_preedit_during_value_reprojection() {
        let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.name", "ui-row-text");
        let size = Vec2::new(360., 600.);
        ui.runtime_mut().scene_mut().request_focus(input);
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(input, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap()
                    .set_cursor(2);
            });
        ui.runtime_mut().scene_mut().update_with_event(
            size,
            Default::default(),
            eui::UiEventKind::Ime(eui::UiImeEvent {
                preedit: "候选".into(),
                cursor: Some((0, 6)),
            }),
        );
        let mut changed = (*document).clone();
        changed.nodes.get_mut(&node).unwrap().name = "New authority value".into();
        views.set_document(Some(Arc::new(changed)), 8);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(control(&mut rows, "widget.name", "ui-row-text"), input);
        ui.runtime()
            .scene()
            .with_widget(input, |widget| {
                let field = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
                assert_eq!(field.cursor(), 2);
                assert_eq!(field.preedit(), "候选");
            })
            .unwrap();
    }
}
