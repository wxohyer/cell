//! Public runtime automation uses the same frozen ApplicationRun and semantic UI driver.
//! No author writer, device event synthesis, private variable or free Host RPC.
use super::*;
use crate::automation::{
    BridgeError, Reply, RuntimeAccess, RuntimeInstanceRef, RuntimeIntent, RuntimeOwnerRef,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn runtime_error(_error: impl std::fmt::Display) -> BridgeError {
    // Host/domain errors can contain user supplied text. Never serialize those payloads outward.
    BridgeError::new(
        "runtime_rejected",
        "runtime operation rejected; inspect editor diagnostics",
    )
}
fn property_value(value: ::blueprint::Value) -> Value {
    match value {
        ::blueprint::Value::Int(value) => json!({"kind":"integer","value":value}),
        ::blueprint::Value::Float(value) if value.is_finite() => {
            json!({"kind":"number","value":value})
        }
        ::blueprint::Value::Bool(value) => json!({"kind":"boolean","value":value}),
        ::blueprint::Value::Color(value) if value.iter().all(|v| v.is_finite()) => {
            json!({"kind":"color","value":value})
        }
        ::blueprint::Value::Vector(value) if value.iter().all(|v| v.is_finite()) => {
            json!({"kind":"vector","value":value})
        }
        ::blueprint::Value::None => json!({"kind":"null"}),
        // Values may be derived from protected input. A public export alone is not a sensitivity policy.
        ::blueprint::Value::Str(_) | ::blueprint::Value::Text(_) | ::blueprint::Value::Name(_) => {
            json!({"kind":"text","redacted":true})
        }
        _ => json!({"redacted":true}),
    }
}
impl CellEditor {
    pub(super) fn automation_runtime_access(&self) -> Option<RuntimeAccess> {
        let shared = self.application_run_ui.shared.borrow();
        let live = shared.as_ref()?;
        Some(RuntimeAccess {
            run: live.run.observe().run,
            assets: live
                .run
                .frozen_input()
                .assets
                .keys()
                .map(|key| key.asset)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
        })
    }
    /// Current Principal and Head check. Called for every control/read/action, including deferred Start completion.
    fn authorize_runtime_observation(&self) -> Result<(), BridgeError> {
        let shared = self.application_run_ui.shared.borrow();
        let live = shared
            .as_ref()
            .ok_or_else(|| BridgeError::new("not_found", "no installed application run"))?;
        if self.application_run_ui.bound_session_generation
            != Some(self.project_controller.application_session_generation())
        {
            return Err(BridgeError::new(
                "instance_changed",
                "run belongs to a retired project session",
            ));
        }
        if self.project_controller.has_pending_author_operation() {
            return Err(BridgeError::new("busy", "author operation is active"));
        }
        let (session, revision, _) = self
            .project_controller
            .application_run_source()
            .map_err(runtime_error)?;
        if session.manifest().project_id != live.run.frozen_input().project {
            return Err(BridgeError::new(
                "instance_changed",
                "run project has retired",
            ));
        }
        let assets = live
            .run
            .frozen_input()
            .assets
            .keys()
            .map(|key| key.asset)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        if assets.is_empty() || assets.len() > 4096 {
            return Err(BridgeError::new(
                "budget_exceeded",
                "runtime authorization closure exceeds limit",
            ));
        }
        session
            .authorize_asset_views(live.run.frozen_input().project, &assets, revision)
            .map_err(BridgeError::from)
    }
    fn runtime_observation(&self) -> Reply {
        self.authorize_runtime_observation()?;
        let shared = self.application_run_ui.shared.borrow();
        let live = shared
            .as_ref()
            .ok_or_else(|| BridgeError::new("not_found", "run retired"))?;
        let observation = live.run.observe();
        let owners=live.run.session().observe_owners().into_iter().map(|owner|json!({
            "handle":RuntimeOwnerRef::from(owner.handle),"kind":format!("{:?}",owner.kind).to_lowercase(),
            "state":format!("{:?}",owner.state).to_lowercase(),"parent":owner.parent.map(RuntimeOwnerRef::from),
            "instances":owner.instances.into_iter().map(RuntimeInstanceRef::from).collect::<Vec<_>>()
        })).collect::<Vec<_>>();
        let instances=live.run.session().observe_owners().into_iter().flat_map(|owner|owner.instances).map(|handle| {
            let instance=live.run.session().observe_instance(handle).map_err(runtime_error)?;
            Ok(json!({"handle":RuntimeInstanceRef::from(handle),"source":{"project":db::ProjectId::from_raw(instance.source.project),"asset":db::AssetId::from_raw(instance.source.resource),"definition":instance.source.definition},"owner_state":format!("{:?}",instance.owner_state).to_lowercase(),"faulted":instance.faulted,"tasks":instance.tasks,"waiting":instance.waiting,"queued_events":instance.queued_events}))
        }).collect::<Result<Vec<_>,BridgeError>>()?;
        let ui=live.host.renderables().into_iter().map(|entry|json!({"owner":RuntimeOwnerRef::from(entry.owner),"asset":entry.asset.asset,"root":entry.root,"region":entry.region,"mount_generation":entry.mount_generation})).collect::<Vec<_>>();
        Ok(
            json!({"run":observation.run,"state":format!("{:?}",observation.state).to_lowercase(),"source_stale":observation.source_stale,"active_seconds":observation.active_time.as_secs_f64(),"owners":owners,"instances":instances,"ui":ui,"tasks":observation.tasks,"waiting":observation.waiting,"service_waits":observation.service_waits,"queued_events":observation.queued_events,"faulted_instances":observation.faulted_instances,"diagnostics":observation.diagnostics.iter().map(|e|json!({"kind":format!("{:?}",e.kind).to_lowercase(),"message_redacted":true})).collect::<Vec<_>>(),"author_history_changed":false}),
        )
    }
    pub(super) fn automation_runtime_poll(&self, sequence: u64) -> Reply {
        if self.application_run_ui.next_sequence != sequence {
            return Err(BridgeError::new(
                "stale_run",
                "run preparation sequence retired",
            ));
        }
        if let Some((completed, result)) = &self.application_run_ui.automation_start_outcome {
            if *completed == sequence {
                result.as_ref().map_err(|_| {
                    BridgeError::new(
                        "run_start_failed",
                        "run preparation or installation failed; inspect editor diagnostics",
                    )
                })?;
                return self.runtime_observation();
            }
        }
        if self
            .application_run_ui
            .preparing
            .as_ref()
            .is_some_and(|pending| pending.sequence == sequence)
        {
            return Ok(json!({"runtime_pending":true,"sequence":sequence}));
        }
        Err(BridgeError::new(
            "run_start_cancelled",
            "original run preparation was cancelled",
        ))
    }
    pub(super) fn automation_runtime_intent(
        &mut self,
        _operation: String,
        intent: RuntimeIntent,
    ) -> Reply {
        intent.validate()?;
        if let RuntimeIntent::CancelStart { sequence } = intent {
            if self
                .application_run_ui
                .preparing
                .as_ref()
                .is_none_or(|pending| pending.sequence != sequence)
            {
                return Err(BridgeError::new(
                    "stale_run",
                    "the exact preparation sequence has retired",
                ));
            }
            self.stop_application_run();
            return Ok(
                json!({"sequence":sequence,"cancel_requested":true,"author_history_changed":false}),
            );
        }
        if let RuntimeIntent::Start { expected_revision } = intent {
            let (_, actual, _) = self
                .project_controller
                .application_run_source()
                .map_err(runtime_error)?;
            if actual != expected_revision {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "start baseline changed",
                ));
            }
            self.start_application_run().map_err(runtime_error)?;
            return Ok(
                json!({"runtime_pending":true,"sequence":self.application_run_ui.next_sequence}),
            );
        }
        if matches!(intent, RuntimeIntent::Observe { run: None })
            && self.application_run_ui.shared.borrow().is_none()
        {
            return Ok(
                json!({"run":null,"state":if self.application_run_ui.preparing.is_some(){"preparing"}else{"stopped"},"preparation":self.application_run_ui.preparing.as_ref().map(|pending|json!({"sequence":pending.sequence})),"author_history_changed":false}),
            );
        }
        self.authorize_runtime_observation()?;
        let current = self
            .automation_runtime_access()
            .ok_or_else(|| BridgeError::new("not_found", "no run"))?
            .run;
        if intent.run().is_some_and(|expected| expected != current) {
            return Err(BridgeError::new("stale_run", "exact requested run retired"));
        }
        match intent {
            RuntimeIntent::CancelStart { .. } | RuntimeIntent::Start { .. } => unreachable!(),
            RuntimeIntent::Pause { .. } => {
                self.pause_application_run().map_err(runtime_error)?;
                self.runtime_observation()
            }
            RuntimeIntent::Resume { .. } => {
                self.resume_application_run().map_err(runtime_error)?;
                self.runtime_observation()
            }
            RuntimeIntent::Stop { .. } => {
                self.stop_application_run();
                Ok(json!({"run":current,"state":"stopped","author_history_changed":false}))
            }
            RuntimeIntent::Observe { .. } => self.runtime_observation(),
            RuntimeIntent::Interfaces { instance } => {
                let shared = self.application_run_ui.shared.borrow();
                let live = shared
                    .as_ref()
                    .ok_or_else(|| BridgeError::new("stale_run", "run retired"))?;
                let interfaces = live
                    .run
                    .session()
                    .observe_public_interfaces(instance.into())
                    .map_err(runtime_error)?;
                let values=interfaces.into_iter().map(|item|json!({"signature":item.signature,"property":item.property.map(property_value)})).collect::<Vec<_>>();
                Ok(
                    json!({"instance":instance,"interfaces":values,"private_variables_available":false}),
                )
            }
            RuntimeIntent::UiObserve { owner } => self.automation_runtime_ui_observe(owner),
            RuntimeIntent::UiPerform {
                owner,
                expected_generation,
                target,
                action,
            } => self.automation_runtime_ui_perform(owner, expected_generation, target, action),
        }
    }
}

fn automation_action(
    action: crate::runtime_ui_host::RuntimeUiAutomationActionKind,
) -> &'static str {
    use crate::runtime_ui_host::RuntimeUiAutomationActionKind as Kind;
    match action {
        Kind::Focus => "focus",
        Kind::Activate => "activate",
        Kind::SetText => "set_text",
        Kind::Submit => "submit",
        Kind::Toggle => "toggle",
        Kind::SetValue => "set_value",
    }
}
impl CellEditor {
    fn automation_runtime_ui_observe(&self, owner: RuntimeOwnerRef) -> Reply {
        use crate::automation::RuntimeObjectRef;
        let shared = self.application_run_ui.shared.borrow();
        let live = shared
            .as_ref()
            .ok_or_else(|| BridgeError::new("stale_run", "run retired"))?;
        live.run
            .session()
            .validate_handle(::blueprint::RuntimeHandle::Owner(owner.into()))
            .map_err(runtime_error)?;
        let observation = live
            .host
            .observe_automation(owner.into())
            .map_err(runtime_error)?;
        let blocked = observation.interaction_blocked
            || !live.surface_visible
            || !live.window_focused
            || live.run.observe().state != cell_runtime::RunState::Running
            || !self
                .declarative
                .runtime()
                .scene()
                .overlay_manager()
                .entries()
                .is_empty();
        let nodes=observation.nodes.into_iter().map(|node|{
            let target=RuntimeObjectRef::from_ui(node.object)?;
            let parent=node.parent.map(RuntimeObjectRef::from_ui).transpose()?;
            let actions=if blocked||!node.visible||!node.enabled {vec![]}else {node.actions.into_iter().map(automation_action).collect::<Vec<_>>()};
            let value=if node.sensitive {Value::Null}else {match node.value {Some(eui::UiValue::Text(text))=>json!({"kind":"text","value":text}),Some(eui::UiValue::Bool(value))=>json!({"kind":"boolean","value":value}),Some(eui::UiValue::Number(value))=>json!({"kind":"number","value":value}),None=>Value::Null}};
            Ok(json!({"source":node.source,"target":target,"parent":parent,"tag":node.tag,"label":node.label,"value":value,"sensitive":node.sensitive,"visible":node.visible&&live.surface_visible,"enabled":node.enabled,"focused":node.focused,"bounds":{"x":node.bounds.min.x,"y":node.bounds.min.y,"width":node.bounds.width(),"height":node.bounds.height()},"clip":{"x":node.clip.min.x,"y":node.clip.min.y,"width":node.clip.width(),"height":node.clip.height()},"actions":actions}))
        }).collect::<Result<Vec<_>,BridgeError>>()?;
        Ok(
            json!({"owner":owner,"asset":observation.asset.asset,"generation":observation.generation,"region":observation.region,"region_generation":observation.region_generation,"viewport":{"width":observation.viewport.x,"height":observation.viewport.y},"interaction_blocked":blocked,"nodes":nodes,"private_widget_ids_available":false}),
        )
    }
    fn automation_runtime_ui_perform(
        &mut self,
        owner: RuntimeOwnerRef,
        generation: String,
        target: crate::automation::RuntimeObjectRef,
        action: crate::automation::RuntimeUiAction,
    ) -> Reply {
        use crate::{
            automation::{RuntimeUiAction, RuntimeUiScalar},
            runtime_ui_host::{RuntimeUiAutomationAction, RuntimeUiHostTarget},
        };
        if !self
            .declarative
            .runtime()
            .scene()
            .overlay_manager()
            .entries()
            .is_empty()
        {
            return Err(BridgeError::new(
                "interaction_blocked",
                "a Workbench overlay owns input",
            ));
        }
        if matches!(action, RuntimeUiAction::Focus)
            && self.current_live_gate() != crate::application_run_control::AuthorStartGate::Ready
        {
            return Err(BridgeError::new(
                "author_draft_active",
                "confirm or cancel author input before moving runtime focus",
            ));
        }
        let view = self
            .application_run_ui
            .view
            .ok_or_else(|| BridgeError::new("not_found", "run surface is unavailable"))?;
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let live = shared
            .as_mut()
            .ok_or_else(|| BridgeError::new("stale_run", "run retired"))?;
        if !live.authorized
            || !live.surface_visible
            || !live.window_focused
            || live.run.observe().state != cell_runtime::RunState::Running
        {
            return Err(BridgeError::new(
                "interaction_blocked",
                "run UI is paused, hidden or unfocused",
            ));
        }
        let handle = target.handle();
        live.run
            .session()
            .validate_handle(::blueprint::RuntimeHandle::Object(handle))
            .map_err(runtime_error)?;
        let observation = live
            .host
            .observe_automation(owner.into())
            .map_err(runtime_error)?;
        let node = observation
            .nodes
            .iter()
            .find(|node| node.object == handle)
            .ok_or_else(|| {
                BridgeError::new(
                    "invalid_handle",
                    "object was not found in the exact owner observation",
                )
            })?;
        if generation != observation.generation {
            return Err(BridgeError::new(
                "stale_observation",
                "UI observation lease retired; observe again",
            ));
        }
        if !node.visible || !node.enabled {
            return Err(BridgeError::new(
                "interaction_blocked",
                "target is hidden or disabled",
            ));
        }
        let wanted = match &action {
            RuntimeUiAction::Focus => "focus",
            RuntimeUiAction::Activate => "activate",
            RuntimeUiAction::SetText { .. } => "set_text",
            RuntimeUiAction::Submit => "submit",
            RuntimeUiAction::Toggle => "toggle",
            RuntimeUiAction::SetValue { .. } => "set_value",
        };
        if !node
            .actions
            .iter()
            .copied()
            .any(|kind| automation_action(kind) == wanted)
        {
            return Err(BridgeError::unsupported(
                "target does not declare the requested semantic action",
            ));
        }
        let host_action = match action {
            RuntimeUiAction::Focus => {
                // Validate the original observation before moving focus, then retire its input lease.
                if !self
                    .declarative
                    .runtime_mut()
                    .scene_mut()
                    .request_focus_silent(view)
                {
                    return Err(BridgeError::new(
                        "interaction_blocked",
                        "outer run surface cannot receive focus",
                    ));
                }
                if let Some(previous) = live.focused.filter(|previous| *previous != owner.into()) {
                    live.host.blur_owner(previous).map_err(runtime_error)?;
                }
                live.host
                    .driver_mut(owner.into())
                    .map_err(runtime_error)?
                    .set_host_focus(true)
                    .map_err(runtime_error)?;
                live.focused = Some(owner.into());
                RuntimeUiAutomationAction::Focus
            }
            action => {
                if live.focused != Some(owner.into())
                    || self.declarative.runtime().scene().focused_widget() != Some(view)
                {
                    return Err(BridgeError::new(
                        "not_focused",
                        "focus this observed target, then reobserve before input",
                    ));
                }
                match action {
                    RuntimeUiAction::Activate => RuntimeUiAutomationAction::Activate,
                    RuntimeUiAction::SetText { value } => RuntimeUiAutomationAction::SetText(value),
                    RuntimeUiAction::Submit => RuntimeUiAutomationAction::Submit,
                    RuntimeUiAction::Toggle => RuntimeUiAutomationAction::Toggle,
                    RuntimeUiAction::SetValue { value } => {
                        RuntimeUiAutomationAction::SetValue(match value {
                            RuntimeUiScalar::Boolean(value) => eui::UiValue::Bool(value),
                            RuntimeUiScalar::Integer(value) => eui::UiValue::Number(value as f64),
                            RuntimeUiScalar::Number(value) => eui::UiValue::Number(value),
                        })
                    }
                    RuntimeUiAction::Focus => unreachable!(),
                }
            }
        };
        let current = live
            .host
            .observe_automation(owner.into())
            .map_err(runtime_error)?;
        let host_target = RuntimeUiHostTarget {
            object: handle,
            generation: current.generation,
        };
        // Formal semantic driver updates runtime model and queues the same Host events as GUI input.
        let _frame = live
            .host
            .perform_automation(live.run.session_mut(), &host_target, host_action)
            .map_err(runtime_error)?;
        live.flush_input = true;
        let after = live
            .host
            .observe_automation(owner.into())
            .map_err(runtime_error)?;
        Ok(
            json!({"accepted":true,"owner":owner,"target":target,"generation":after.generation,"author_history_changed":false,"event_effects":"queued for the shared runtime scheduler; observe run state separately"}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_property_values_never_expose_unmarked_text_or_opaque_objects() {
        for value in [
            ::blueprint::Value::Str("not-a-real-password".into()),
            ::blueprint::Value::Text("not-a-real-password".into()),
            ::blueprint::Value::Name("not-a-real-password".into()),
            ::blueprint::Value::Object("not-a-real-password".into()),
        ] {
            let encoded = property_value(value).to_string();
            assert!(!encoded.contains("not-a-real-password"));
            assert!(encoded.contains("redacted"));
        }
        assert_eq!(property_value(::blueprint::Value::Float(2.5))["value"], 2.5);
        assert_eq!(
            property_value(::blueprint::Value::Bool(true))["value"],
            true
        );
        assert_eq!(property_value(::blueprint::Value::None)["kind"], "null");
    }
}
