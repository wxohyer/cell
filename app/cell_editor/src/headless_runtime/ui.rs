//! Windowless semantic UI adapter over the original RuntimeUiHost model.
use super::*;
use crate::automation::{RuntimeObjectRef, RuntimeOwnerRef, RuntimeUiAction, RuntimeUiScalar};
fn action_name(action: crate::runtime_ui_host::RuntimeUiAutomationActionKind) -> &'static str {
    use crate::runtime_ui_host::RuntimeUiAutomationActionKind::*;
    match action {
        Focus => "focus",
        Activate => "activate",
        SetText => "set_text",
        Submit => "submit",
        Toggle => "toggle",
        SetValue => "set_value",
        ScrollIntoView => "scroll_into_view",
        PointerDrag => "pointer_drag",
        PointerWheel => "pointer_wheel",
    }
}
impl HeadlessRuntime {
    pub(super) fn ui_observation(&self, owner: RuntimeOwnerRef) -> Reply {
        let live = self
            .live
            .as_ref()
            .ok_or_else(|| BridgeError::new("stale_run", "Run retired"))?;
        live.run
            .session()
            .validate_handle(blueprint::RuntimeHandle::Owner(owner.into()))
            .map_err(rejected)?;
        let observation = live
            .host
            .observe_automation(owner.into())
            .map_err(rejected)?;
        let blocked = observation.interaction_blocked
            || live.run.observe().state != cell_runtime::RunState::Running;
        let raw_nodes = observation.nodes;
        let vp_w = observation.viewport.x;
        let vp_h = observation.viewport.y;
        let parent_map: std::collections::HashMap<_, _> = raw_nodes
            .iter()
            .filter_map(|n| n.parent.map(|p| (n.object, p)))
            .collect();
        let source_by_object: std::collections::HashMap<_, _> = raw_nodes
            .iter()
            .map(|n| (n.object, n.source))
            .collect();
        let mut children_counts: std::collections::HashMap<_, usize> =
            std::collections::HashMap::new();
        for &p in parent_map.values() {
            *children_counts.entry(p).or_insert(0) += 1;
        }
        let bounds_map: std::collections::HashMap<_, _> = raw_nodes
            .iter()
            .map(|n| (n.object, n.bounds))
            .collect();
        let is_ancestor = |anc, mut cur| -> bool {
            while let Some(&p) = parent_map.get(&cur) {
                if p == anc {
                    return true;
                }
                cur = p;
            }
            false
        };
        let nodes = raw_nodes
            .iter()
            .enumerate()
            .map(|(idx, node)| {
                let target = RuntimeObjectRef::from_ui(node.object)?;
                let parent = node.parent.map(RuntimeObjectRef::from_ui).transpose()?;
                let parent_id = node
                    .parent
                    .and_then(|p| source_by_object.get(&p))
                    .map(|s| s.to_string());
                let children_count = children_counts.get(&node.object).copied().unwrap_or(0);
                let value = if node.sensitive {
                    Value::Null
                } else {
                    match &node.value {
                        Some(eui::UiValue::Text(value)) => json!({"kind":"text","value":value}),
                        Some(eui::UiValue::Bool(value)) => json!({"kind":"boolean","value":value}),
                        Some(eui::UiValue::Number(value)) => json!({"kind":"number","value":value}),
                        Some(eui::UiValue::Range { start, end }) => {
                            json!({"kind":"range","start":start,"end":end})
                        }
                        None => Value::Null,
                    }
                };
                let b = node.bounds;
                let in_viewport = b.width() > 0.5
                    && b.height() > 0.5
                    && b.min.x >= -0.5
                    && b.min.y >= -0.5
                    && b.max.x <= vp_w + 0.5
                    && b.max.y <= vp_h + 0.5;
                let in_parent = node
                    .parent
                    .and_then(|pid| bounds_map.get(&pid))
                    .map(|pb| {
                        b.min.x >= pb.min.x - 1.0
                            && b.min.y >= pb.min.y - 1.0
                            && b.max.x <= pb.max.x + 1.0
                            && b.max.y <= pb.max.y + 1.0
                    })
                    .unwrap_or(true);
                let cx = (b.min.x + b.max.x) * 0.5;
                let cy = (b.min.y + b.max.y) * 0.5;
                let occluded = node.visible
                    && b.width() > 0.5
                    && b.height() > 0.5
                    && raw_nodes[idx + 1..].iter().any(|other| {
                        other.object != node.object
                            && other.visible
                            && other.bounds.width() > 0.5
                            && other.bounds.height() > 0.5
                            && !is_ancestor(other.object, node.object)
                            && !is_ancestor(node.object, other.object)
                            && cx >= other.bounds.min.x
                            && cx <= other.bounds.max.x
                            && cy >= other.bounds.min.y
                            && cy <= other.bounds.max.y
                    });
                let hit_testable = node.visible && node.enabled && in_viewport && in_parent && !occluded;
                let actions: Vec<&'static str> = if blocked || !node.enabled {
                    vec![]
                } else if !node.visible {
                    node.actions
                        .iter()
                        .copied()
                        .filter(|a| matches!(a, crate::runtime_ui_host::RuntimeUiAutomationActionKind::ScrollIntoView))
                        .map(action_name)
                        .collect()
                } else {
                    node.actions.iter().copied().map(action_name).collect()
                };
                Ok(json!({
                    "id": node.source.to_string(),
                    "node_id": node.source,
                    "author_name": node.name,
                    "kind": "ui.widget",
                    "widget_kind": node.tag,
                    "parent_id": parent_id,
                    "children_count": children_count,
                    "source": node.source,
                    "target": target,
                    "input_generation": node.input_generation,
                    "parent": parent,
                    "tag": node.tag,
                    "name": node.name,
                    "label": node.label,
                    "value": value,
                    "sensitive": node.sensitive,
                    "visible": node.visible,
                    "enabled": node.enabled,
                    "focused": node.focused,
                    "in_viewport": in_viewport,
                    "in_parent": in_parent,
                    "occluded": occluded,
                    "hit_testable": hit_testable,
                    "bounds": {"x": b.min.x, "y": b.min.y, "width": b.width(), "height": b.height()},
                    "state": {
                        "visible": node.visible,
                        "enabled": node.enabled,
                        "focused": node.focused,
                        "label": node.label,
                        "value": value,
                        "in_viewport": in_viewport,
                        "in_parent": in_parent,
                        "occluded": occluded,
                        "hit_testable": hit_testable,
                    },
                    "actions": actions,
                    "affordance_kinds": actions
                }))
            })
            .collect::<Result<Vec<_>, BridgeError>>()?;
        let node_count = nodes.len();
        Ok(
            json!({"schema_version": cell_editor_host::automation::read_contract::READ_ENVELOPE_SCHEMA_VERSION,
            "owner":owner,"asset":observation.asset.asset,"generation":observation.generation,"region":observation.region,
            "region_generation":observation.region_generation,"viewport":{"width":observation.viewport.x,"height":observation.viewport.y},"interaction_blocked":blocked,"nodes":nodes,"private_widget_ids_available":false,
            "meta": {"projection_level": "runtime_ui", "total_nodes": node_count, "returned_nodes": node_count}}),
        )
    }
    pub(super) fn ui_perform(
        &mut self,
        owner: RuntimeOwnerRef,
        generation: String,
        target: RuntimeObjectRef,
        action: RuntimeUiAction,
    ) -> Reply {
        let live = self
            .live
            .as_mut()
            .ok_or_else(|| BridgeError::new("stale_run", "Run retired"))?;
        if live.run.observe().state != cell_runtime::RunState::Running {
            return Err(BridgeError::new(
                "interaction_blocked",
                "Run UI is paused or stopped",
            ));
        }
        if target.owner != owner {
            return Err(BridgeError::new("invalid_handle", "target owner differs"));
        }
        live.run
            .session()
            .validate_handle(blueprint::RuntimeHandle::Object(target.handle()))
            .map_err(rejected)?;
        let observation = live
            .host
            .observe_automation(owner.into())
            .map_err(rejected)?;
        let node = observation
            .nodes
            .iter()
            .find(|node| node.object == target.handle())
            .ok_or_else(|| BridgeError::new("invalid_handle", "target retired"))?;
        if generation != node.input_generation && generation != observation.generation {
            return Err(BridgeError::new(
                "stale_observation",
                "exact UI observation retired",
            ));
        }
        let is_scroll = matches!(action, RuntimeUiAction::ScrollIntoView);
        if (!is_scroll && !node.visible) || !node.enabled || observation.interaction_blocked {
            return Err(BridgeError::new(
                "interaction_blocked",
                "target is not interactive",
            ));
        }
        let wanted = match action {
            RuntimeUiAction::Focus => "focus",
            RuntimeUiAction::Activate => "activate",
            RuntimeUiAction::SetText { .. } => "set_text",
            RuntimeUiAction::Submit => "submit",
            RuntimeUiAction::Toggle => "toggle",
            RuntimeUiAction::SetValue { .. } => "set_value",
            RuntimeUiAction::ScrollIntoView => "scroll_into_view",
            RuntimeUiAction::PointerDrag { .. } => "pointer_drag",
            RuntimeUiAction::PointerWheel { .. } => "pointer_wheel",
        };
        if !node
            .actions
            .iter()
            .copied()
            .any(|kind| action_name(kind) == wanted)
        {
            return Err(BridgeError::unsupported(
                "target does not declare requested action",
            ));
        }
        use crate::runtime_ui_host::{RuntimeUiAutomationAction as A, RuntimeUiHostTarget};
        let action = match action {
            RuntimeUiAction::Focus => {
                if let Some(previous) = self.focused.filter(|previous| *previous != owner.into()) {
                    live.host.blur_owner(previous).map_err(rejected)?;
                }
                live.host
                    .driver_mut(owner.into())
                    .map_err(rejected)?
                    .set_host_focus(true)
                    .map_err(rejected)?;
                self.focused = Some(owner.into());
                A::Focus
            }
            RuntimeUiAction::ScrollIntoView => A::ScrollIntoView,
            RuntimeUiAction::PointerWheel { position, delta } => A::PointerWheel { position, delta },
            RuntimeUiAction::PointerDrag {
                from,
                to,
                button,
                steps,
            } => A::PointerDrag {
                from,
                to,
                button: match button {
                    crate::automation::RuntimePointerButton::Primary => eui::PointerButton::Primary,
                    crate::automation::RuntimePointerButton::Secondary => {
                        eui::PointerButton::Secondary
                    }
                    crate::automation::RuntimePointerButton::Middle => eui::PointerButton::Middle,
                },
                steps,
            },
            action => {
                if self.focused.is_none() {
                    live.host
                        .driver_mut(owner.into())
                        .map_err(rejected)?
                        .set_host_focus(true)
                        .map_err(rejected)?;
                    self.focused = Some(owner.into());
                } else if self.focused != Some(owner.into()) {
                    return Err(BridgeError::new(
                        "not_focused",
                        "focus exact runtime target and reobserve",
                    ));
                }
                match action {
                    RuntimeUiAction::Activate => A::Activate,
                    RuntimeUiAction::SetText { value } => A::SetText(value),
                    RuntimeUiAction::Submit => A::Submit,
                    RuntimeUiAction::Toggle => A::Toggle,
                    RuntimeUiAction::SetValue { value } => A::SetValue(match value {
                        RuntimeUiScalar::Boolean(v) => eui::UiValue::Bool(v),
                        RuntimeUiScalar::Integer(v) => eui::UiValue::Number(v as f64),
                        RuntimeUiScalar::Number(v) => eui::UiValue::Number(v),
                    }),
                    RuntimeUiAction::Focus
                    | RuntimeUiAction::ScrollIntoView
                    | RuntimeUiAction::PointerDrag { .. }
                    | RuntimeUiAction::PointerWheel { .. } => unreachable!(),
                }
            }
        };
        let current = live
            .host
            .observe_automation(owner.into())
            .map_err(rejected)?;
        let new_generation = if generation == observation.generation {
            current.generation.clone()
        } else {
            current
                .nodes
                .iter()
                .find(|node| node.object == target.handle())
                .ok_or_else(|| BridgeError::new("invalid_handle", "target retired during focus"))?
                .input_generation
                .clone()
        };
        let before_state: std::collections::BTreeMap<_, _> = current
            .nodes
            .iter()
            .map(|n| {
                (
                    n.source,
                    (
                        n.name.clone(),
                        n.tag.clone(),
                        n.label.clone(),
                        if n.sensitive { None } else { n.value.clone() },
                        n.visible,
                        n.enabled,
                        n.focused,
                    ),
                )
            })
            .collect();
        live.host
            .perform_automation(
                live.run.session_mut(),
                &RuntimeUiHostTarget {
                    object: target.handle(),
                    generation: new_generation,
                },
                action,
            )
            .map_err(rejected)?;
        let current = live
            .host
            .observe_automation(owner.into())
            .map_err(rejected)?;
        let affected: Vec<Value> = current
            .nodes
            .iter()
            .filter_map(|n| {
                let after_val = if n.sensitive { None } else { n.value.clone() };
                let changed = before_state.get(&n.source).is_none_or(|b| {
                    b.2 != n.label
                        || b.3 != after_val
                        || b.4 != n.visible
                        || b.5 != n.enabled
                        || b.6 != n.focused
                });
                if !changed {
                    return None;
                }
                let fmt_val = |v: &Option<eui::UiValue>| match v {
                    Some(eui::UiValue::Text(s)) => json!({"kind": "text", "value": s}),
                    Some(eui::UiValue::Bool(b)) => json!({"kind": "boolean", "value": b}),
                    Some(eui::UiValue::Number(num)) => json!({"kind": "number", "value": num}),
                    Some(eui::UiValue::Range { start, end }) => {
                        json!({"kind": "range", "start": start, "end": end})
                    }
                    None => Value::Null,
                };
                let before_json = before_state
                    .get(&n.source)
                    .map(|b| {
                        json!({
                            "label": b.2,
                            "value": fmt_val(&b.3),
                            "visible": b.4,
                            "enabled": b.5,
                            "focused": b.6,
                        })
                    })
                    .unwrap_or(Value::Null);
                Some(json!({
                    "id": n.source.to_string(),
                    "author_name": n.name,
                    "widget_kind": n.tag,
                    "before": before_json,
                    "after": {
                        "label": n.label,
                        "value": fmt_val(&after_val),
                        "visible": n.visible,
                        "enabled": n.enabled,
                        "focused": n.focused,
                    }
                }))
            })
            .collect();
        Ok(
            json!({"accepted":true,"owner":owner,"target":target,"generation":current.generation,"author_history_changed":false,"affected":affected,"event_effects":"queued for original runtime scheduler"}),
        )
    }
}
