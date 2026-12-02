//! Selected UI field projection from accepted author images and the current canvas draft.
use super::*;
use crate::inspector_schema::InspectorFields;
use std::{
    collections::{BTreeSet, VecDeque},
    rc::Weak,
};
use ui_editor::{layout_document::UiLayoutNode, slot_inspector::slot_field_effects};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiInspectorChange {
    Context,
    Fields(Vec<String>),
    Structure,
}

#[derive(Clone)]
pub struct UiInspectorCursor {
    owner: Weak<RefCell<State>>,
    projection: u64,
}

/// Selection and context for mounting rows and admitting edits. Field values are read separately.
#[derive(Clone, Debug, PartialEq)]
pub struct UiInspectorFrame {
    pub root: UiNodeId,
    pub revision: u64,
    pub selected: UiNodeId,
    pub selected_nodes: Vec<UiNodeId>,
    pub geometry: Option<PreviewGeneration>,
    pub editable: bool,
    pub can_edit: bool,
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Default)]
pub(super) struct UiInspectorProjection {
    generation: u64,
    changes: VecDeque<UiInspectorChange>,
    draft: Vec<(UiNodeId, StoredSlot)>,
    pending_canvas: bool,
}

impl UiInspectorProjection {
    pub(super) fn pending_canvas(&self) -> bool {
        self.pending_canvas
    }

    pub(super) fn hand_off_canvas(&mut self) {
        self.pending_canvas = !self.draft.is_empty();
    }

    fn take_canvas(&mut self) -> Vec<(UiNodeId, StoredSlot)> {
        self.pending_canvas = false;
        std::mem::take(&mut self.draft)
    }

    pub(super) fn record(&mut self, change: UiInspectorChange) {
        if change == UiInspectorChange::Context {
            return;
        }
        const RETAINED_CHANGES: usize = 32;
        if self.changes.len() == RETAINED_CHANGES {
            self.changes.pop_front();
        }
        self.changes.push_back(change);
        self.generation = self
            .generation
            .checked_add(1)
            .expect("inspector generation exhausted");
    }

    pub(super) fn structure(&mut self) {
        self.record(UiInspectorChange::Structure);
    }

    fn since(&self, previous: u64) -> UiInspectorChange {
        let Some(count) = self
            .generation
            .checked_sub(previous)
            .and_then(|n| usize::try_from(n).ok())
        else {
            return UiInspectorChange::Structure;
        };
        let Some(first) = self.changes.len().checked_sub(count) else {
            return UiInspectorChange::Structure;
        };
        let mut effects = Effects::default();
        for change in self.changes.iter().skip(first) {
            match change {
                UiInspectorChange::Structure => return UiInspectorChange::Structure,
                UiInspectorChange::Fields(fields) => effects.fields.extend(fields.iter().cloned()),
                UiInspectorChange::Context => {}
            }
        }
        effects.finish()
    }
}

#[derive(Default)]
struct Effects {
    structure: bool,
    fields: BTreeSet<String>,
}

impl Effects {
    fn field(&mut self, key: &str) {
        self.fields.insert(key.into());
    }

    fn slots(&mut self, before: Option<StoredSlot>, after: Option<StoredSlot>) {
        if before == after {
            return;
        }
        let Some((before, after)) = before.zip(after) else {
            self.structure = true;
            return;
        };
        if let Some(fields) = slot_field_effects(before, after) {
            if fields.iter().any(|key| {
                matches!(
                    *key,
                    "anchor.x.point.at"
                        | "anchor.y.point.at"
                        | "anchor.x.stretch.min"
                        | "anchor.x.stretch.max"
                        | "anchor.y.stretch.min"
                        | "anchor.y.stretch.max"
                )
            }) {
                self.field("anchor.preset");
            }
            self.fields
                .extend(fields.into_iter().map(|key| format!("slot.{key}")));
        } else {
            self.structure = true;
        }
    }

    fn node(&mut self, before: &UiLayoutNode, after: &UiLayoutNode, styled: bool, single: bool) {
        self.structure |=
            before.tag != after.tag || before.resource_instance != after.resource_instance;
        // Stylesheet selectors can depend on the names of any selected widget.
        self.structure |= styled && before.name != after.name;
        if single {
            if before.name != after.name {
                self.field("widget.name");
            }
            if before.text != after.text {
                self.field("widget.text");
            }
            if before.visible != after.visible {
                self.field("widget.visible");
            }
        }
        if before.attributes != after.attributes {
            self.structure |=
                styled && before.attributes.get("class") != after.attributes.get("class");
            for key in before.attributes.keys().chain(after.attributes.keys()) {
                if before.attributes.get(key) != after.attributes.get(key) {
                    self.fields.insert(format!("attribute.{key}"));
                    if single {
                        match key.as_str() {
                            "cell-size" => self.field("container.cell_size"),
                            "columns" => self.field("container.columns"),
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    fn finish(self) -> UiInspectorChange {
        if self.structure {
            UiInspectorChange::Structure
        } else if self.fields.is_empty() {
            UiInspectorChange::Context
        } else {
            UiInspectorChange::Fields(self.fields.into_iter().collect())
        }
    }
}

impl State {
    fn inspector_selection(&self) -> Option<(&LayoutDocument, UiNodeId)> {
        let doc = self.document.as_deref()?;
        let selected = self.selected?;
        doc.nodes.contains_key(&selected).then_some((doc, selected))
    }

    fn inspector_targets(&self) -> &[UiNodeId] {
        if self.selected_nodes.is_empty() {
            self.selected.as_slice()
        } else {
            &self.selected_nodes
        }
    }

    fn accepted_slot(&self, id: UiNodeId) -> Option<StoredSlot> {
        match &self.preview {
            Some(preview) => preview.stored_slot(id),
            None => self.document.as_ref()?.layout(id).copied(),
        }
    }

    fn displayed_slot(&self, id: UiNodeId) -> Option<StoredSlot> {
        self.inspector
            .draft
            .iter()
            .find_map(|&(target, slot)| (target == id).then_some(slot))
            .or_else(|| self.accepted_slot(id))
    }

    fn inspector_fields(
        &self,
    ) -> Option<
        InspectorFields<
            '_,
            impl Fn(UiNodeId) -> Option<StoredSlot>,
            impl Fn(UiNodeId) -> Option<UiNodeId>,
        >,
    > {
        let (document, selected) = self.inspector_selection()?;
        Some(InspectorFields {
            document,
            selected,
            selected_nodes: &self.selected_nodes,
            preset_keep_rect: self.preset_keep_rect,
            registry: &self.registry,
            stylesheet: self.preview.as_ref().map(LayoutPreview::stylesheet),
            slot: |id| self.displayed_slot(id),
            parent: |id| match &self.preview {
                Some(preview) => preview.parent_of(id),
                None => document.parent_of(id),
            },
        })
    }

    pub(super) fn inspector_field(&self, key: &str, values: bool) -> Option<UiInspectorFieldSpec> {
        if key.starts_with("plot.") {
            return plot_bindings::fields(self)
                .into_iter()
                .find(|field| field.key == key);
        }
        self.inspector_fields()?.field(key, values)
    }

    pub(super) fn set_inspector_draft(&mut self, draft: &[(UiNodeId, StoredSlot)]) {
        if self.inspector.draft == draft {
            return;
        }
        let mut effects = Effects::default();
        let previous = self.inspector.take_canvas();
        for &id in self.inspector_targets() {
            let find = |slots: &[(UiNodeId, StoredSlot)]| {
                slots
                    .iter()
                    .find_map(|&(node, slot)| (node == id).then_some(slot))
            };
            let old = find(&previous);
            let new = find(draft);
            if old != new {
                let accepted = self.accepted_slot(id);
                effects.slots(old.or(accepted), new.or(accepted));
            }
        }
        let mut current = previous;
        current.clear();
        current.extend_from_slice(draft);
        self.inspector.draft = current;
        self.inspector.record(effects.finish());
    }

    pub(super) fn note_inspector_receipt(
        &mut self,
        document: &LayoutDocument,
        receipt: &crate::UiPropertyReceipt,
    ) {
        let mut effects = Effects::default();
        let previous_draft = self.inspector.take_canvas();
        let selected = self.inspector_targets();
        let single = selected.len() == 1;
        for &(target, slot) in &previous_draft {
            if selected.contains(&target) {
                effects.slots(Some(slot), self.accepted_slot(target));
            }
        }
        for patch in &receipt.nodes {
            if selected.contains(&patch.after.id) {
                effects.node(
                    &patch.before,
                    &patch.after,
                    !document.stylesheet.is_empty(),
                    single,
                );
            }
            if single
                && patch.before.name != patch.after.name
                && patch
                    .after
                    .children
                    .iter()
                    .any(|link| selected.contains(&link.child))
            {
                effects.field("widget.parent");
            }
            for (before, after) in patch.slots_changed() {
                if selected.contains(&before.child)
                    && !previous_draft
                        .iter()
                        .any(|(target, _)| *target == before.child)
                {
                    effects.slots(Some(before.slot), Some(after.slot));
                }
            }
        }
        self.inspector.record(effects.finish());
    }

    pub(super) fn note_inspector_document(&mut self, next: Option<&LayoutDocument>) {
        let Some((before, after)) = self.document.as_deref().zip(next) else {
            self.inspector.take_canvas();
            self.inspector.structure();
            return;
        };
        let mut effects = Effects::default();
        let selected = self.inspector_targets();
        effects.structure = before.root != after.root
            || before.stylesheet != after.stylesheet
            || self.plot_draft.is_some()
            || self.plot_catalog.is_some()
            || self.plot_catalog_error.is_some();
        if !effects.structure && selected.len() == 1 {
            effects.structure = before.attachment != after.attachment;
            if selected
                .first()
                .and_then(|id| before.nodes.get(id))
                .is_some_and(|node| node.tag == "Plot")
            {
                effects.structure |= before
                    .plot_curves
                    .iter()
                    .filter(|curve| selected.contains(&curve.target))
                    .ne(after
                        .plot_curves
                        .iter()
                        .filter(|curve| selected.contains(&curve.target)));
            }
        }
        for &id in selected {
            if effects.structure {
                break;
            }
            let Some((old, new)) = before.nodes.get(&id).zip(after.nodes.get(&id)) else {
                effects.structure = true;
                break;
            };
            effects.node(old, new, !after.stylesheet.is_empty(), selected.len() == 1);
            let old_parent = match &self.preview {
                Some(preview) => preview.parent_of(id),
                None => before.parent_of(id),
            };
            let new_parent = after.parent_of(id);
            if old_parent != new_parent {
                effects.structure = true;
            } else if let Some(parent) = new_parent {
                let (old, new) = (&before.nodes[&parent], &after.nodes[&parent]);
                effects.structure |= old.tag != new.tag;
                if selected.len() == 1 && old.name != new.name {
                    effects.field("widget.parent");
                }
                effects.slots(
                    self.displayed_slot(id),
                    new.children
                        .iter()
                        .find(|link| link.child == id)
                        .map(|link| link.slot),
                );
            }
        }
        self.inspector.take_canvas();
        self.inspector.record(effects.finish());
    }
}

impl UiAuthorViews {
    /// Clears a transferred display candidate when the Project command settles
    /// without a new author image. This does not affect the dispatched command.
    pub fn discard_pending_canvas_inspector_preview(&self) {
        let mut state = self.state.borrow_mut();
        if state.inspector.pending_canvas() {
            state.set_inspector_draft(&[]);
            state.epoch = state.epoch.wrapping_add(1);
        }
    }

    pub fn inspector_frame(&self) -> Option<UiInspectorFrame> {
        let state = self.state.borrow();
        let (document, selected) = state.inspector_selection()?;
        let can_edit = state.surface == UiAuthorSurface::Layout
            && state.mode == UiAuthorMode::Design
            && !state.read_only;
        Some(UiInspectorFrame {
            root: document.root,
            revision: state.revision,
            selected,
            selected_nodes: state.selected_nodes.clone(),
            geometry: state
                .preview
                .as_ref()
                .and_then(|preview| preview.geometry())
                .map(|geometry| geometry.generation),
            editable: can_edit && !state.busy,
            can_edit,
            busy: state.busy,
            error: state.host_error.as_ref().or(state.error.as_ref()).cloned(),
        })
    }

    pub(crate) fn inspector_selection_title(&self) -> Option<String> {
        let state = self.state.borrow();
        let (document, selected) = state.inspector_selection()?;
        let tag = document.nodes.get(&selected)?.tag.as_str();
        let mixed = state
            .inspector_targets()
            .iter()
            .filter_map(|id| document.nodes.get(id))
            .any(|node| node.tag != tag);
        Some(if mixed { "多种控件" } else { tag }.to_owned())
    }

    pub fn inspector_change(
        &self,
        previous: Option<&UiInspectorCursor>,
    ) -> Option<(UiInspectorCursor, UiInspectorChange)> {
        let state = self.state.borrow();
        state.inspector_selection()?;
        let cursor = UiInspectorCursor {
            owner: Rc::downgrade(&self.state),
            projection: state.inspector.generation,
        };
        let change = match previous.filter(|old| old.owner.ptr_eq(&cursor.owner)) {
            Some(old) => state.inspector.since(old.projection),
            None => UiInspectorChange::Structure,
        };
        Some((cursor, change))
    }

    pub(crate) fn inspector_has_change_since(&self, previous: &UiInspectorCursor) -> bool {
        !previous.owner.ptr_eq(&Rc::downgrade(&self.state))
            || previous.projection != self.state.borrow().inspector.generation
    }

    pub fn inspector_field(&self, key: &str) -> Option<UiInspectorFieldSpec> {
        self.state.borrow().inspector_field(key, true)
    }

    pub fn inspector_structure(&self) -> Vec<UiInspectorFieldSpec> {
        let state = self.state.borrow();
        let Some(fields) = state.inspector_fields() else {
            return Vec::new();
        };
        let mut rows = fields.all(false);
        rows.extend(plot_bindings::fields(&state));
        rows
    }

    pub fn inspector_events(&self) -> Vec<UiBehaviorEvent> {
        let state = self.state.borrow();
        let Some((document, selected)) = state.inspector_selection() else {
            return Vec::new();
        };
        if state.selected_nodes.len() > 1 || state.surface != UiAuthorSurface::Layout {
            Vec::new()
        } else {
            behavior_events(document, (selected != document.root).then_some(selected))
        }
    }
}
