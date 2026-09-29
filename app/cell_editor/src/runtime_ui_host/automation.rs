//! Public runtime UI user intents; never forwards a frame or protected value to the wire.
use super::*;
use math::Rect;
use ui_editor_frontend::runtime_instance::{
    RuntimeUiAutomationAction, RuntimeUiAutomationActionKind, RuntimeUiAutomationTarget,
};
#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeUiHostAutomationNode {
    pub object: RuntimeObjectHandle,
    pub parent: Option<RuntimeObjectHandle>,
    pub source: UiNodeId,
    pub tag: String,
    pub bounds: Rect,
    pub clip: Rect,
    pub visible: bool,
    pub enabled: bool,
    pub focused: bool,
    pub sensitive: bool,
    pub label: Option<String>,
    pub value: Option<UiValue>,
    pub actions: Vec<RuntimeUiAutomationActionKind>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeUiHostObservation {
    pub owner: OwnerHandle,
    pub generation: String,
    pub region: String,
    pub region_generation: u64,
    pub source: SourceOwner,
    pub asset: FrozenAssetKey,
    pub viewport: Vec2,
    pub interaction_blocked: bool,
    pub nodes: Vec<RuntimeUiHostAutomationNode>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeUiHostTarget {
    pub object: RuntimeObjectHandle,
    pub generation: String,
}
impl RuntimeUiHost {
    pub fn observe_automation(&self, owner: OwnerHandle) -> Result<RuntimeUiHostObservation> {
        let record = self.record(owner)?;
        if record.close_pending {
            return Err(RuntimeUiHostError::NotReady);
        }
        let (region, generation) = record.region.as_ref().ok_or(RuntimeUiHostError::NotReady)?;
        let current = self
            .regions
            .get(region)
            .ok_or(RuntimeUiHostError::RegionUnknown)?;
        if current.occupant != Some(owner) || current.generation != *generation {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        let observation = record
            .driver
            .observe_automation()
            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
        let nodes = observation
            .nodes
            .into_iter()
            .map(|n| {
                let object = *record
                    .objects
                    .get(&n.source)
                    .ok_or(RuntimeUiHostError::InvalidHandle)?;
                if object.owner != owner || object.kind != ObjectKind::UiWidget {
                    return Err(RuntimeUiHostError::InvalidHandle);
                }
                let parent = n.parent.and_then(|p| record.objects.get(&p).copied());
                Ok(RuntimeUiHostAutomationNode {
                    object,
                    parent,
                    source: n.source,
                    tag: n.tag,
                    bounds: n.bounds,
                    clip: n.clip,
                    visible: n.visible,
                    enabled: n.enabled,
                    focused: n.focused,
                    sensitive: n.sensitive,
                    label: n.label,
                    value: n.value,
                    actions: n.actions,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let opaque = format!(
            "{:?}|{:?}|{}|{}|{}",
            owner, record.source, region, generation, observation.generation
        );
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        opaque.hash(&mut h);
        Ok(RuntimeUiHostObservation {
            owner,
            generation: format!("host:{:016x}:{}", h.finish(), observation.generation),
            region: region.clone(),
            region_generation: *generation,
            source: record.source,
            asset: record.key,
            viewport: observation.viewport,
            interaction_blocked: observation.interaction_blocked,
            nodes,
        })
    }
    pub fn perform_automation(
        &mut self,
        session: &mut RunSession,
        target: &RuntimeUiHostTarget,
        action: RuntimeUiAutomationAction,
    ) -> Result<RuntimeUiFrame> {
        self.synchronize_gate(session.observe().state)?;
        if session.observe().state != RunState::Running {
            return Err(RuntimeUiHostError::Paused);
        }
        session
            .validate_handle(RuntimeHandle::Object(target.object))
            .map_err(|_| RuntimeUiHostError::InvalidHandle)?;
        if target.object.kind != ObjectKind::UiWidget {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        let owner = target.object.owner;
        let observation = self.observe_automation(owner)?;
        if target.generation.len() > 384 || observation.generation != target.generation {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        let node = observation
            .nodes
            .iter()
            .find(|n| n.object == target.object)
            .ok_or(RuntimeUiHostError::InvalidHandle)?;
        if node.sensitive
            && matches!(
                action,
                RuntimeUiAutomationAction::SetText(_) | RuntimeUiAutomationAction::SetValue(_)
            )
        {
            return Err(RuntimeUiHostError::SensitiveValueUnsupported);
        }
        if !node.actions.contains(&action.kind()) {
            return Err(RuntimeUiHostError::Unsupported);
        }
        let source_node = node.source;
        let inner = self
            .record(owner)?
            .driver
            .observe_automation()
            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
        // Handle equality includes full runtime object and Owner generations. Source
        // identity cannot be replaced by a node name or an outer author widget.
        if self.record(owner)?.objects.get(&source_node) != Some(&target.object) {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        let frame = self
            .record_mut(owner)?
            .driver
            .perform_automation(
                &RuntimeUiAutomationTarget {
                    source: source_node,
                    generation: inner.generation,
                },
                action,
            )
            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
        let record = self.record(owner)?;
        let source = record.source;
        let instance = record.instance;
        if let Some(instance) = instance {
            if !frame.events.is_empty() {
                session
                    .invalidate_host_state(instance)
                    .map_err(|e| RuntimeUiHostError::Runtime(e.to_string()))?;
            }
            for event in &frame.events {
                if !self.record(owner)?.objects.contains_key(&event.source) {
                    return Err(RuntimeUiHostError::InvalidHandle);
                }
                if let Err(problem) = self.route_event(session, instance, source, event) {
                    self.diagnose(problem);
                }
            }
        }
        Ok(frame)
    }
}
