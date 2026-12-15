//! Price the same raw heads and lowered Slot/visibility/region projections
//! that the accepted candidate will validate. Persisted member records borrow
//! their field strings directly; they never become an unpaid UiLayoutNode.
use super::scope::{lookup, wire_id, wire_steps};
use super::*;
use cell_semantics::SemanticValue as V;
use cell_ui_eui::slot::{authoring_region_shape, authoring_slot_shape, authoring_slot_shape_upper};
use eui::declarative::{
    AuthoringInputShape as Shape, AuthoringValidationUpper as Upper, StyleSheetShape,
    WidgetChildPolicy, WidgetFactoryRegistry,
};
use serde_json::Value;

fn unsupported() -> ProjectCommandError {
    ProjectCommandError::new(
        cell_project::ProjectErrorCode::Unsupported,
        "affected UI factory has no local validation cost contract",
    )
}
#[derive(Clone, Copy)]
struct SlotFee {
    fields: Shape,
    region: Option<(&'static str, Shape)>,
}
impl SlotFee {
    fn known(slot: Option<StoredSlot>) -> Self {
        Self {
            fields: slot.map(authoring_slot_shape).unwrap_or_default(),
            region: slot.and_then(|s| match s {
                StoredSlot::Dock { region, .. } => Some((region.tag(), authoring_region_shape(s)?)),
                _ => None,
            }),
        }
    }
    fn unknown(dock: bool) -> Self {
        let fields = authoring_slot_shape_upper();
        // The region has at most four fields (size/min/max/resizable),
        // collectively bounded by the unresolved child Slot's field upper.
        Self {
            fields,
            region: dock.then_some(("Bottom", fields)),
        }
    }
    fn wire(value: &Value) -> Result<Self, ProjectCommandError> {
        let kind = value
            .get("link")
            .and_then(|v| v.get("slot"))
            .and_then(|v| v.get("kind"))
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("missing persisted UI Slot kind"))?;
        Ok(if kind == "content" {
            Self::known(None)
        } else {
            Self::unknown(kind == "dock")
        })
    }
}
struct Cost<'a> {
    root: &'a UiOwningWorking,
    registry: &'a WidgetFactoryRegistry,
    sheet: StyleSheetShape,
    upper: Upper,
}
impl Cost<'_> {
    fn add(&mut self, cost: Option<Upper>) -> Result<(), ProjectCommandError> {
        let c = cost.ok_or_else(unsupported)?;
        self.upper.work_units = self
            .upper
            .work_units
            .checked_add(c.work_units)
            .ok_or_else(|| budget("UI validation work overflow"))?;
        self.upper.staged_bytes = self
            .upper
            .staged_bytes
            .checked_add(c.staged_bytes)
            .ok_or_else(|| budget("UI validation stage overflow"))?;
        Ok(())
    }
    fn head(
        &mut self,
        tag: &str,
        mut shape: Shape,
        visible: bool,
        slot: SlotFee,
        edge: bool,
    ) -> Result<(), ProjectCommandError> {
        let mut outer_tag = tag;
        if !visible {
            self.add(self.registry.authoring_node_upper(tag, shape, self.sheet))?;
            self.add(self.registry.authoring_edge_upper(tag, shape, self.sheet))?;
            shape = cell_ui_eui::lowering::hidden_input_shape(None);
            outer_tag = "Visibility";
        }
        shape
            .add_slot_fields(slot.fields)
            .ok_or_else(|| budget("UI lowered Slot shape overflow"))?;
        self.add(
            self.registry
                .authoring_node_upper(outer_tag, shape, self.sheet),
        )?;
        if edge {
            self.add(
                self.registry
                    .authoring_edge_upper(outer_tag, shape, self.sheet),
            )?;
            if let Some((region, shape)) = slot.region {
                self.add(
                    self.registry
                        .authoring_edge_upper(region, shape, self.sheet),
                )?;
            }
        }
        Ok(())
    }
    fn installed(
        &mut self,
        id: UiNodeId,
        slot: Option<SlotFee>,
        edge: bool,
    ) -> Result<(), ProjectCommandError> {
        let Some(n) = self.root.raw_node(id) else {
            return Ok(());
        }; // new record pays its own validation
        let fields = self
            .root
            .tree
            .weights
            .get(&id)
            .ok_or_else(|| invalid("missing widget cost shape"))?;
        let fee = slot.unwrap_or_else(|| SlotFee::known(self.root.rendered_incoming(id)));
        self.head(
            cell_ui_eui::lowering::render_tag(n),
            fields.shape,
            n.visible,
            fee,
            edge,
        )
    }
    fn parent(&mut self, id: UiNodeId) -> Result<UiNodeId, ProjectCommandError> {
        let p = self
            .root
            .tree
            .parent(id)
            .ok_or_else(|| invalid("UI child has no incoming Slot"))?;
        self.installed(p, None, false)?;
        Ok(p)
    }
    fn default_slot(&self, parent: UiNodeId) -> Result<SlotFee, ProjectCommandError> {
        let tag = &self
            .root
            .raw_node(parent)
            .ok_or_else(|| invalid("missing UI parent"))?
            .tag;
        let mut slot = crate::layout_document::default_slot(self.registry, tag).map_err(invalid)?;
        match &mut slot {
            StoredSlot::Grid { row, column, .. } => {
                *row = u16::MAX;
                *column = u16::MAX;
            }
            StoredSlot::Dock { .. } => slot = StoredSlot::dock(cell_ui::StoredDockRegion::Bottom),
            _ => {}
        }
        Ok(SlotFee::known(Some(slot)))
    }
    fn explicit_slot(&self, parent: UiNodeId) -> SlotFee {
        let dock = self
            .root
            .raw_node(parent)
            .and_then(|p| self.registry.layout_descriptor(&p.tag))
            .is_some_and(|d| d.child_slot == eui::declarative::SlotParentKind::Dock);
        SlotFee::unknown(dock)
    }
    fn birth(
        &mut self,
        tag: &str,
        name_bytes: usize,
        slot: SlotFee,
    ) -> Result<(), ProjectCommandError> {
        let text = crate::project_adapter::default_widget_text(tag);
        let shape = Shape::widget(tag, name_bytes, text)
            .ok_or_else(|| budget("UI widget shape overflow"))?;
        self.head(tag, shape, true, slot, true)
    }
    fn prepare(&mut self, r: &SemanticActionRequest) -> Result<(), ProjectCommandError> {
        let target = lookup(self.root, &r.target)?;
        match r.operation.as_str() {
            "ui.widget_create" | "ui.widget_replace_content" => {
                self.installed(target, None, false)?;
                let Some(V::Text(kind)) = r.arguments.get("ui.widget_kind") else {
                    return Err(invalid("missing widget kind"));
                };
                let tag = crate::layout_document::author_widget_tag_ref(self.registry, kind)
                    .ok_or_else(|| invalid("unknown widget kind"))?;
                let name_bytes = match r.arguments.get("ui.name") {
                    Some(V::Text(s)) => s.len(),
                    _ => tag.len() + 8,
                };
                let slot = if r.operation.as_str() == "ui.widget_replace_content" {
                    SlotFee::known(None)
                } else if r.arguments.contains_key("ui.slot") {
                    self.explicit_slot(target)
                } else {
                    self.default_slot(target)?
                };
                self.birth(tag, name_bytes, slot)?;
                if self
                    .registry
                    .descriptor_ref(tag)
                    .is_some_and(|d| d.child_policy == WidgetChildPolicy::Single)
                {
                    self.birth("AnchorPanel", "content".len() + 8, SlotFee::known(None))?;
                }
            }
            "ui.widget_delete" => match r.arguments.get("ui.nodes") {
                None => {
                    self.parent(target)?;
                }
                Some(V::List(l)) => {
                    for v in l {
                        let V::Reference(r) = v else {
                            return Err(invalid("invalid deletion target"));
                        };
                        self.parent(lookup(self.root, r)?)?;
                    }
                }
                _ => return Err(invalid("invalid deletion selection")),
            },
            "ui.widget_reorder" => {
                self.parent(target)?;
                self.installed(target, None, true)?;
            }
            "ui.widget_reparent" => {
                self.parent(target)?;
                let Some(V::Reference(p)) = r.arguments.get("ui.parent") else {
                    return Err(invalid("missing UI parent"));
                };
                let parent = lookup(self.root, p)?;
                self.installed(parent, None, false)?;
                let fee = match r.arguments.get("ui.layout_policy") {
                    Some(V::Text(s)) if s == "reset" => Some(self.default_slot(parent)?),
                    Some(V::Text(s)) if s == "explicit" => Some(self.explicit_slot(parent)),
                    _ => None,
                };
                self.installed(target, fee, true)?;
            }
            "ui.layout_set" => {
                let source = self.root;
                let mut item = |id| {
                    let p = self.parent(id)?;
                    self.installed(id, Some(self.explicit_slot(p)), true)
                };
                match r.arguments.get("ui.edits") {
                    None => item(target)?,
                    Some(V::List(values)) => {
                        for v in values {
                            let V::Object(o) = v else {
                                return Err(invalid("invalid layout entry"));
                            };
                            let Some(V::Reference(id)) = o.get("ui.node") else {
                                return Err(invalid("missing layout target"));
                            };
                            item(lookup(source, id)?)?;
                        }
                    }
                    _ => return Err(invalid("invalid layout selection")),
                }
            }
            _ => return Err(invalid("unknown UI tree validation")),
        }
        Ok(())
    }
}

/// The persisted enum carries internal typed node fields. Scan the paid record
/// exactly once to bound all its dynamic strings; no owned model is decoded.
fn restored_head(n: &Value) -> Result<(&str, Shape, bool), ProjectCommandError> {
    if n.get("resource_instance").is_some_and(|v| !v.is_null()) {
        return Err(unsupported());
    }
    let field = |k: &str| {
        n.get(k)
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("incomplete UI node record"))
    };
    let tag = field("tag")?;
    let name = field("name")?;
    let text = field("text")?;
    let attrs = n
        .get("attributes")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid("missing UI attributes"))?;
    let mut shape = Shape::widget(tag, name.len(), text)
        .ok_or_else(|| budget("UI restored widget shape overflow"))?;
    for (key, value) in attrs {
        let value = value
            .as_str()
            .ok_or_else(|| invalid("invalid UI attribute"))?;
        shape
            .add_widget_attribute(key, value)
            .ok_or_else(|| budget("UI restored attribute shape overflow"))?;
    }
    Ok((
        tag,
        shape,
        n.get("visible")
            .and_then(Value::as_bool)
            .ok_or_else(|| invalid("missing UI visibility"))?,
    ))
}
impl TreePlan {
    pub(crate) fn validation_upper(
        root: &UiOwningWorking,
        request: &SemanticActionRequest,
        sheet: StyleSheetShape,
    ) -> Result<Upper, ProjectCommandError> {
        cell_ui_eui::with_author_registry(|registry| {
            let mut cost = Cost {
                root,
                registry,
                sheet,
                upper: Upper::default(),
            };
            cost.prepare(request)?;
            Ok(cost.upper)
        })
    }
    pub(crate) fn transition_validation_upper(
        root: &UiOwningWorking,
        records: &Value,
        reverse: bool,
        sheet: StyleSheetShape,
    ) -> Result<Upper, ProjectCommandError> {
        let (old, new) = if reverse {
            ("after", "before")
        } else {
            ("before", "after")
        };
        cell_ui_eui::with_author_registry(|registry| {
            let mut cost = Cost {
                root,
                registry,
                sheet,
                upper: Upper::default(),
            };
            for step in wire_steps(records)? {
                match step.get("kind").and_then(Value::as_str) {
                    Some("node") => {
                        let image = step
                            .get(new)
                            .ok_or_else(|| invalid("missing UI node image"))?;
                        if !image.is_null() {
                            let (tag, shape, visible) = restored_head(image)?;
                            cost.head(tag, shape, visible, SlotFee::unknown(true), true)?;
                        }
                    }
                    Some("edge") => {
                        let child = wire_id(step, "child")?;
                        let before = step
                            .get(old)
                            .ok_or_else(|| invalid("missing previous edge image"))?;
                        let after = step
                            .get(new)
                            .ok_or_else(|| invalid("missing UI edge image"))?;
                        if !before.is_null() {
                            cost.installed(wire_id(before, "parent")?, None, false)?;
                        }
                        if !after.is_null() {
                            if before.get("parent") != after.get("parent") {
                                cost.installed(wire_id(after, "parent")?, None, false)?;
                            }
                            cost.installed(child, Some(SlotFee::wire(after)?), true)?;
                        }
                    }
                    _ => return Err(invalid("unknown UI validation record")),
                }
            }
            Ok(cost.upper)
        })
    }
}

impl TreePlan {
    pub(crate) fn copy_parent_upper(
        root: &UiOwningWorking,
        parent: UiNodeId,
    ) -> Result<Upper, ProjectCommandError> {
        cell_ui_eui::with_author_registry(|registry| {
            let mut cost = Cost {
                root,
                registry,
                sheet: root.style_shape,
                upper: Upper::default(),
            };
            cost.installed(parent, None, false)?;
            Ok(cost.upper)
        })
    }
    /// The detached input is checked once under its original sheet and an
    /// OverlayPanel wrapper. The newly named and styled fields are then
    /// checked against the destination and its adapted inbound Slot.
    pub(crate) fn copy_head_upper(
        root: &UiOwningWorking,
        sheet: StyleSheetShape,
        tag: &str,
        shape: Shape,
        visible: bool,
        resolve_only: bool,
    ) -> Result<Upper, ProjectCommandError> {
        cell_ui_eui::with_author_registry(|registry| {
            if resolve_only {
                return registry
                    .authoring_edge_upper(tag, shape, sheet)
                    .ok_or_else(unsupported);
            }
            let mut cost = Cost {
                root,
                registry,
                sheet,
                upper: Upper::default(),
            };
            cost.head(tag, shape, visible, SlotFee::unknown(true), true)?;
            Ok(cost.upper)
        })
    }
}
