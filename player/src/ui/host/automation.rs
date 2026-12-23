//! Public runtime UI user intents; never forwards a frame or protected value to the wire.
use super::super::runtime_instance::{
    RuntimeUiAutomationAction, RuntimeUiAutomationActionKind, RuntimeUiAutomationTarget,
};
use super::*;
use math::Rect;
#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeUiHostAutomationNode {
    pub input_generation: String,
    pub object: RuntimeObjectHandle,
    pub parent: Option<RuntimeObjectHandle>,
    pub source: UiNodeId,
    pub tag: String,
    pub name: Option<String>,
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
        let region_owner = self.root_region_owner(owner)?;
        let region_record = self.record(region_owner)?;
        let (region, generation) = region_record
            .region
            .as_ref()
            .ok_or(RuntimeUiHostError::NotReady)?;
        let current = self
            .regions
            .get(region)
            .ok_or(RuntimeUiHostError::RegionUnknown)?;
        if current.occupant != Some(region_owner) || current.generation != *generation {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        let mut nodes = Vec::new();
        let mut observations = String::new();
        let mut blocked = false;
        for root in record.driver.view_roots() {
            let target = resource_input::Target { owner, view: root };
            let Ok(rect) = self.target_rect(target, 0) else {
                continue;
            };
            let clip = self.target_clip(target, 0)?;
            let observation = record
                .driver
                .observe_view_automation(root)
                .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
            observations.push_str(&observation.generation);
            observations.push_str(&format!("{:?}|{:?}|{}", rect, clip, root));
            blocked |= observation.interaction_blocked;
            for n in observation.nodes {
                let object = *record
                    .objects
                    .get(&n.source)
                    .ok_or(RuntimeUiHostError::InvalidHandle)?;
                if object.owner != owner || object.kind != ObjectKind::UiWidget {
                    return Err(RuntimeUiHostError::InvalidHandle);
                }
                let bounds = Rect::from_min_max(n.bounds.min + rect.min, n.bounds.max + rect.min);
                let min = Vec2::new(
                    (n.clip.min.x + rect.min.x).max(clip.min.x),
                    (n.clip.min.y + rect.min.y).max(clip.min.y),
                );
                let max = Vec2::new(
                    (n.clip.max.x + rect.min.x).min(clip.max.x).max(min.x),
                    (n.clip.max.y + rect.min.y).min(clip.max.y).max(min.y),
                );
                let visible = n.visible
                    && bounds.max.x > min.x
                    && bounds.min.x < max.x
                    && bounds.max.y > min.y
                    && bounds.min.y < max.y;
                nodes.push(RuntimeUiHostAutomationNode {
                    input_generation: n.input_generation,
                    object,
                    parent: n.parent.and_then(|p| record.objects.get(&p).copied()),
                    source: n.source,
                    tag: n.tag,
                    name: n.name,
                    bounds,
                    clip: Rect::from_min_max(min, max),
                    visible,
                    enabled: n.enabled,
                    focused: n.focused,
                    sensitive: n.sensitive,
                    label: n.label,
                    value: n.value,
                    actions: if visible { n.actions } else { Vec::new() },
                });
            }
        }
        let opaque = format!(
            "{:?}|{:?}|{}|{}|{}",
            owner, record.source, region, generation, observations
        );
        use std::hash::{Hash, Hasher};
        for node in &mut nodes {
            let mut input = std::collections::hash_map::DefaultHasher::new();
            owner.hash(&mut input);
            node.object.hash(&mut input);
            record.source.hash(&mut input);
            record.key.asset.hash(&mut input);
            record.key.pinned.hash(&mut input);
            region_owner.hash(&mut input);
            region.hash(&mut input);
            generation.hash(&mut input);
            region_record.driver.input_lease().hash(&mut input);
            self.focused_leaf.get(&region_owner).hash(&mut input);
            blocked.hash(&mut input);
            node.input_generation.hash(&mut input);
            node.parent.hash(&mut input);
            for x in [
                node.bounds.min.x,
                node.bounds.min.y,
                node.bounds.max.x,
                node.bounds.max.y,
                node.clip.min.x,
                node.clip.min.y,
                node.clip.max.x,
                node.clip.max.y,
            ] {
                x.to_bits().hash(&mut input);
            }
            node.visible.hash(&mut input);
            node.actions.hash(&mut input);
            node.input_generation = format!("host-target:{:016x}", input.finish());
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        opaque.hash(&mut h);
        Ok(RuntimeUiHostObservation {
            owner,
            generation: format!("host:{:016x}", h.finish()),
            region: region.clone(),
            region_generation: *generation,
            source: record.source,
            asset: record.key,
            viewport: region_record
                .driver
                .view_size(region_record.driver.main_view())
                .unwrap_or_default(),
            interaction_blocked: blocked,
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
        let node = observation
            .nodes
            .iter()
            .find(|n| n.object == target.object)
            .ok_or(RuntimeUiHostError::InvalidHandle)?;
        if target.generation.len() > 384
            || (observation.generation != target.generation
                && node.input_generation != target.generation)
        {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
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
        let view = self
            .record(owner)?
            .driver
            .view_for_node(source_node)
            .ok_or(RuntimeUiHostError::InvalidHandle)?;
        let region_owner = self.root_region_owner(owner)?;
        self.focus_leaf(region_owner, Some(resource_input::Target { owner, view }))?;
        let inner = self
            .record(owner)?
            .driver
            .observe_automation()
            .map_err(|e| RuntimeUiHostError::Driver(e.to_string()))?;
        let inner_generation = inner
            .nodes
            .iter()
            .find(|node| node.source == source_node)
            .ok_or(RuntimeUiHostError::InvalidHandle)?
            .input_generation
            .clone();
        // Handle equality includes full runtime object and Owner generations. Source
        // identity cannot be replaced by a node name or an outer author widget.
        if self.record(owner)?.objects.get(&source_node) != Some(&target.object) {
            return Err(RuntimeUiHostError::InvalidHandle);
        }
        self.admit_value_budget(owner)?;
        let mut frame = self
            .record_mut(owner)?
            .driver
            .perform_automation(
                &RuntimeUiAutomationTarget {
                    source: source_node,
                    generation: inner_generation,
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
        frame.frame.ime_position = frame
            .frame
            .ime_position
            .map(|point| point + self.focused_mount_rect(owner).unwrap().min);
        self.refresh_resource_views(region_owner)?;
        frame.frame.mesh = self.record(region_owner)?.driver.cached_mesh();
        Ok(frame)
    }
}
