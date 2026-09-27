//! Typed FX author bindings. Runtime clocks and sampled particles are never serialized here.
use super::{
    PrefabInstanceId, SceneComponentId, SceneComponentKind, SceneDocument, SceneDocumentError,
    SceneEntityId, SceneTransform,
};
use crate::asset::{AssetRef, LocalId};
use db::AssetId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const SCENE_EFFECTS_SCHEMA_VERSION: u32 = 4;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectComponent {
    pub effect: AssetRef,
    pub enabled: bool,
    pub seed_override: Option<u32>,
    pub tint: [f32; 4],
    pub intensity: f32,
    pub anchors: BTreeMap<LocalId, EffectAnchorBinding>,
    pub clock: EffectClockBinding,
    pub clip_phase_maps: Vec<EffectClipPhaseMap>,
    pub phase_offset_ticks: i64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectAnchorBinding {
    pub target: EffectTarget,
    pub offset: SceneTransform,
}
/// Scene identity is scoped to the owning Project Command. A target cannot cross projects.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "scope", rename_all = "snake_case", deny_unknown_fields)]
pub enum EffectTarget {
    Scene {
        scene: AssetId,
        entity: SceneEntityId,
        component: SceneComponentId,
        instance_path: Vec<PrefabInstanceId>,
        model_node: Option<EffectModelNode>,
    },
    PrefabLocal {
        entity: SceneEntityId,
        component: SceneComponentId,
        model_node: Option<EffectModelNode>,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectModelNode {
    pub model: AssetRef,
    pub node: LocalId,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EffectClockBinding {
    Scene { group: LocalId },
    Animator { target: EffectTarget },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectClipPhaseMap {
    pub clip: AssetRef,
    pub target: EffectTarget,
    pub phase_start_tick: u32,
    pub phase_end_tick: u32,
}
impl EffectTarget {
    pub fn entity(&self) -> SceneEntityId {
        match self {
            Self::Scene { entity, .. } | Self::PrefabLocal { entity, .. } => *entity,
        }
    }
    pub fn component(&self) -> SceneComponentId {
        match self {
            Self::Scene { component, .. } | Self::PrefabLocal { component, .. } => *component,
        }
    }
    pub fn model_node(&self) -> Option<&EffectModelNode> {
        match self {
            Self::Scene { model_node, .. } | Self::PrefabLocal { model_node, .. } => {
                model_node.as_ref()
            }
        }
    }
    pub fn model_node_mut(&mut self) -> Option<&mut EffectModelNode> {
        match self {
            Self::Scene { model_node, .. } | Self::PrefabLocal { model_node, .. } => {
                model_node.as_mut()
            }
        }
    }
}
impl EffectComponent {
    pub fn targets(&self) -> impl Iterator<Item = &EffectTarget> {
        self.anchors
            .values()
            .map(|a| &a.target)
            .chain(match &self.clock {
                EffectClockBinding::Animator { target } => Some(target),
                _ => None,
            })
            .chain(self.clip_phase_maps.iter().map(|m| &m.target))
    }
    pub fn visit_targets_mut(&mut self, mut f: impl FnMut(&mut EffectTarget)) {
        for a in self.anchors.values_mut() {
            f(&mut a.target);
        }
        if let EffectClockBinding::Animator { target } = &mut self.clock {
            f(target);
        }
        for m in &mut self.clip_phase_maps {
            f(&mut m.target);
        }
    }
    pub fn validate(&self) -> Result<(), SceneDocumentError> {
        let invalid = || SceneDocumentError::InvalidEffect;
        if self.anchors.is_empty()
            || self.anchors.len() > 16
            || self.clip_phase_maps.len() > 64
            || !self.intensity.is_finite()
            || !(0.0..=16.0).contains(&self.intensity)
            || self
                .tint
                .iter()
                .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
            || self.phase_offset_ticks.unsigned_abs() > 7200
        {
            return Err(invalid());
        }
        for a in self.anchors.values() {
            a.offset.validate()?;
        }
        for target in self.targets() {
            if let EffectTarget::Scene { instance_path, .. } = target {
                if instance_path.len() > 1 {
                    return Err(invalid());
                }
            }
        }
        let mut clips = std::collections::BTreeSet::new();
        for map in &self.clip_phase_maps {
            if map.phase_start_tick >= map.phase_end_tick
                || map.phase_end_tick > 7200
                || !clips.insert(map.clip.asset)
            {
                return Err(invalid());
            }
        }
        match &self.clock {
            EffectClockBinding::Scene { .. } if !self.clip_phase_maps.is_empty() => {
                return Err(invalid());
            }
            EffectClockBinding::Animator { target }
                if self.clip_phase_maps.is_empty()
                    || self.clip_phase_maps.iter().any(|m| &m.target != target) =>
            {
                return Err(invalid());
            }
            _ => {}
        }
        Ok(())
    }
}
impl SceneDocument {
    pub fn migrate_effects(&self) -> Result<Option<Self>, SceneDocumentError> {
        self.validate()?;
        if self.schema_version >= SCENE_EFFECTS_SCHEMA_VERSION {
            return Ok(None);
        }
        let mut result = self.migrate_runtime()?.unwrap_or_else(|| self.clone());
        result.schema_version = SCENE_EFFECTS_SCHEMA_VERSION;
        result.validate()?;
        Ok(Some(result))
    }
    pub(crate) fn validate_effects(&self) -> Result<(), SceneDocumentError> {
        for component in self.components.values() {
            if let SceneComponentKind::Effect(effect) = &component.kind {
                if self.schema_version < SCENE_EFFECTS_SCHEMA_VERSION {
                    return Err(SceneDocumentError::InvalidEffect);
                }
                effect.validate()?;
            }
        }
        Ok(())
    }
}
