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
        let nodes=observation.nodes.into_iter().map(|node|{
            let target=RuntimeObjectRef::from_ui(node.object)?;
            let parent=node.parent.map(RuntimeObjectRef::from_ui).transpose()?;
            let value=if node.sensitive {Value::Null}else{match node.value {
                Some(eui::UiValue::Text(value))=>json!({"kind":"text","value":value}),
                Some(eui::UiValue::Bool(value))=>json!({"kind":"boolean","value":value}),
                Some(eui::UiValue::Number(value))=>json!({"kind":"number","value":value}),Some(eui::UiValue::Range{start,end})=>json!({"kind":"range","start":start,"end":end}),None=>Value::Null}};
            let actions=if blocked||!node.enabled {vec![]}else if !node.visible {node.actions.into_iter().filter(|a| matches!(a, crate::runtime_ui_host::RuntimeUiAutomationActionKind::ScrollIntoView)).map(action_name).collect()}else{node.actions.into_iter().map(action_name).collect()};
            Ok(json!({"source":node.source,"target":target,"input_generation":node.input_generation,"parent":parent,
                "tag":node.tag,"label":node.label,"value":value,"sensitive":node.sensitive,"visible":node.visible,"enabled":node.enabled,"focused":node.focused,
                "bounds":{"x":node.bounds.min.x,"y":node.bounds.min.y,"width":node.bounds.width(),"height":node.bounds.height()},"actions":actions}))
        }).collect::<Result<Vec<_>,BridgeError>>()?;
        Ok(
            json!({"owner":owner,"asset":observation.asset.asset,"generation":observation.generation,"region":observation.region,
            "region_generation":observation.region_generation,"viewport":{"width":observation.viewport.x,"height":observation.viewport.y},"interaction_blocked":blocked,"nodes":nodes,"private_widget_ids_available":false}),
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
                    RuntimeUiAction::Focus | RuntimeUiAction::ScrollIntoView => unreachable!(),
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
        Ok(
            json!({"accepted":true,"owner":owner,"target":target,"generation":current.generation,"author_history_changed":false,"event_effects":"queued for original runtime scheduler"}),
        )
    }
}
