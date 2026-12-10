//! Control-layer runtime host for Effect assets with embedded or shared blueprints.
use crate::prepared::{PlayerRunAsset, PreparedPlayerInput};
use blueprint::{
    BindingOwner, EffectCallId, HostOperation, HostOperationSpec, HostValues, InstanceHandle,
    InvocationScope, LocalSource, ObjectKind, OwnerHandle, OwnerLocalSource, RuntimeHandle,
    RuntimeObjectHandle, SourceOwner, Value, builtin_operation_specs,
};
use cell_3d::asset::LocalId;
use cell_3d::effects::{
    EffectAsset, PlayMode, effect_anchor_object_id, effect_emitter_object_id,
};
use cell_resources::RuntimeAssetKey;
use cell_runtime::{OwnerKind, RunSession, RunState};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Debug, PartialEq)]
pub struct EffectAnchorTransformOverride {
    pub translation: [f64; 3],
    pub rotation_euler_degrees: [f64; 3],
    pub scale: [f64; 3],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EffectPlaybackState {
    pub playing: bool,
    pub paused: bool,
    pub elapsed_seconds: f64,
    pub completed: bool,
    pub anchor_transforms: BTreeMap<LocalId, EffectAnchorTransformOverride>,
    pub emitter_enabled: BTreeMap<LocalId, bool>,
    pub emitter_rates: BTreeMap<LocalId, f64>,
}

#[derive(Default)]
struct EffectOwnerRecord {
    key: Option<RuntimeAssetKey>,
    effect: Option<Arc<EffectAsset>>,
    mounted: bool,
    instance: Option<InstanceHandle>,
    self_object: Option<RuntimeObjectHandle>,
    anchor_ids: BTreeMap<cell_id::CellId, LocalId>,
    emitter_ids: BTreeMap<cell_id::CellId, LocalId>,
    anchors: BTreeMap<RuntimeObjectHandle, LocalId>,
    emitters: BTreeMap<RuntimeObjectHandle, LocalId>,
    playback: EffectPlaybackState,
}

pub struct RuntimeEffectHost {
    input: Arc<PreparedPlayerInput>,
    owners: BTreeMap<OwnerHandle, EffectOwnerRecord>,
    gate: RunState,
}

impl RuntimeEffectHost {
    pub fn new(input: Arc<PreparedPlayerInput>) -> Self {
        Self {
            input,
            owners: BTreeMap::new(),
            gate: RunState::Running,
        }
    }

    pub fn synchronize_gate(&mut self, state: RunState) {
        self.gate = state;
    }

    pub fn owner_asset(&self, owner: OwnerHandle) -> Result<RuntimeAssetKey, String> {
        self.owners
            .get(&owner)
            .and_then(|record| record.key)
            .ok_or_else(|| "特效运行宿主不存在或未准备".into())
    }

    pub fn playback_state(&self, owner: OwnerHandle) -> Option<&EffectPlaybackState> {
        self.owners.get(&owner).map(|record| &record.playback)
    }

    pub fn prepare_owner(
        &mut self,
        owner: OwnerHandle,
        kind: OwnerKind,
        _parent: Option<OwnerHandle>,
    ) -> Result<(), String> {
        if kind != OwnerKind::Effect {
            return Ok(());
        }
        if self.owners.contains_key(&owner) {
            return Err("特效运行宿主已注册".into());
        }
        self.owners.insert(owner, EffectOwnerRecord::default());
        Ok(())
    }

    pub fn prepare_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &PlayerRunAsset,
    ) -> Result<Vec<LocalSource>, String> {
        let effect = self.stage_effect(owner, asset)?;
        let owner_asset = asset.key.asset.into_raw();
        let source_owner = SourceOwner {
            project: self.input.frozen.project.into_raw(),
            resource: owner_asset,
            definition: blueprint_definition::DefinitionId::from_raw(owner_asset),
        };
        let mut sources = Vec::with_capacity(1 + effect.anchors.len() + effect.emitters.len());
        sources.push(LocalSource {
            owner: source_owner,
            kind: ObjectKind::EffectInstance,
            object: owner_asset,
        });
        for anchor in &effect.anchors {
            sources.push(LocalSource {
                owner: source_owner,
                kind: ObjectKind::EffectAnchor,
                object: effect_anchor_object_id(owner_asset, &anchor.id),
            });
        }
        for emitter in &effect.emitters {
            sources.push(LocalSource {
                owner: source_owner,
                kind: ObjectKind::EffectEmitter,
                object: effect_emitter_object_id(owner_asset, &emitter.id),
            });
        }
        Ok(sources)
    }

    pub fn prepare_binding_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &PlayerRunAsset,
        site: BindingOwner,
    ) -> Result<Vec<OwnerLocalSource>, String> {
        let effect = self.stage_effect(owner, asset)?;
        let owner_asset = asset.key.asset.into_raw();
        let mut sources = Vec::with_capacity(1 + effect.anchors.len() + effect.emitters.len());
        sources.push(OwnerLocalSource {
            owner: site,
            kind: ObjectKind::EffectInstance,
            object: owner_asset,
        });
        for anchor in &effect.anchors {
            sources.push(OwnerLocalSource {
                owner: site,
                kind: ObjectKind::EffectAnchor,
                object: effect_anchor_object_id(owner_asset, &anchor.id),
            });
        }
        for emitter in &effect.emitters {
            sources.push(OwnerLocalSource {
                owner: site,
                kind: ObjectKind::EffectEmitter,
                object: effect_emitter_object_id(owner_asset, &emitter.id),
            });
        }
        Ok(sources)
    }

    fn stage_effect(
        &mut self,
        owner: OwnerHandle,
        asset: &PlayerRunAsset,
    ) -> Result<Arc<EffectAsset>, String> {
        let effect = self
            .input
            .effects
            .get(&asset.key)
            .cloned()
            .ok_or_else(|| "特效运行时快照缺失".to_owned())?;
        let record = self
            .owners
            .get_mut(&owner)
            .ok_or_else(|| "特效运行宿主未准备".to_owned())?;
        let owner_asset = asset.key.asset.into_raw();
        record.key = Some(asset.key);
        record.effect = Some(effect.clone());
        record.anchor_ids.clear();
        record.emitter_ids.clear();
        record.playback = EffectPlaybackState::default();
        for anchor in &effect.anchors {
            record
                .anchor_ids
                .insert(effect_anchor_object_id(owner_asset, &anchor.id), anchor.id.clone());
        }
        for emitter in &effect.emitters {
            record.emitter_ids.insert(
                effect_emitter_object_id(owner_asset, &emitter.id),
                emitter.id.clone(),
            );
            record.playback.emitter_enabled.insert(emitter.id.clone(), true);
            record
                .playback
                .emitter_rates
                .insert(emitter.id.clone(), f64::from(emitter.rate_per_second));
        }
        Ok(effect)
    }

    pub fn bind_binding_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(OwnerLocalSource, RuntimeObjectHandle)],
    ) -> Result<(), String> {
        let record = self
            .owners
            .get_mut(&owner)
            .ok_or_else(|| "特效运行宿主未准备".to_owned())?;
        for (source, handle) in objects {
            match source.kind {
                ObjectKind::EffectInstance => {
                    record.self_object = Some(*handle);
                }
                ObjectKind::EffectAnchor => {
                    if let Some(id) = record.anchor_ids.get(&source.object).cloned() {
                        record.anchors.insert(*handle, id);
                    }
                }
                ObjectKind::EffectEmitter => {
                    if let Some(id) = record.emitter_ids.get(&source.object).cloned() {
                        record.emitters.insert(*handle, id);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn bind_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(LocalSource, RuntimeObjectHandle)],
    ) -> Result<(), String> {
        let record = self
            .owners
            .get_mut(&owner)
            .ok_or_else(|| "特效运行宿主未准备".to_owned())?;
        for (source, handle) in objects {
            match source.kind {
                ObjectKind::EffectInstance => {
                    record.self_object = Some(*handle);
                }
                ObjectKind::EffectAnchor => {
                    if let Some(id) = record.anchor_ids.get(&source.object).cloned() {
                        record.anchors.insert(*handle, id);
                    }
                }
                ObjectKind::EffectEmitter => {
                    if let Some(id) = record.emitter_ids.get(&source.object).cloned() {
                        record.emitters.insert(*handle, id);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn bind_instance(
        &mut self,
        owner: OwnerHandle,
        instance: Option<InstanceHandle>,
    ) -> Result<(), String> {
        let record = self
            .owners
            .get_mut(&owner)
            .ok_or_else(|| "特效运行宿主未准备".to_owned())?;
        record.instance = instance;
        Ok(())
    }

    pub fn mount_owner(&mut self, owner: OwnerHandle) -> Result<(), String> {
        let record = self
            .owners
            .get_mut(&owner)
            .ok_or_else(|| "特效运行宿主未准备".to_owned())?;
        record.mounted = true;
        record.playback.playing = true;
        record.playback.paused = false;
        record.playback.completed = false;
        Ok(())
    }

    pub fn retire_owner(&mut self, owner: OwnerHandle) {
        self.owners.remove(&owner);
    }

    pub fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        matches!(
            operation,
            HostOperation::EffectPlay
                | HostOperation::EffectPause
                | HostOperation::EffectStop
                | HostOperation::EffectRestart
                | HostOperation::EffectSetAnchorTransform
                | HostOperation::EffectSetEmitterEnabled
                | HostOperation::EffectSetEmitterRate
        )
        .then(|| {
            builtin_operation_specs()
                .into_iter()
                .find(|spec| spec.operation == operation)
        })
        .flatten()
    }

    pub fn advance(&mut self, session: &mut RunSession, delta_seconds: f64) -> Result<bool, String> {
        if self.gate != RunState::Running || delta_seconds <= 0.0 {
            return Ok(false);
        }
        let mut changed = false;
        let mut completed_instances = Vec::new();
        for record in self.owners.values_mut() {
            if !record.mounted
                || !record.playback.playing
                || record.playback.paused
                || record.playback.completed
            {
                continue;
            }
            let Some(effect) = &record.effect else {
                continue;
            };
            record.playback.elapsed_seconds += delta_seconds;
            changed = true;
            let duration =
                f64::from(effect.duration_ticks) / f64::from(effect.tick_rate.max(1));
            if duration > 0.0 && record.playback.elapsed_seconds >= duration {
                match effect.play_mode {
                    PlayMode::Once => {
                        record.playback.elapsed_seconds = duration;
                        record.playback.playing = false;
                        record.playback.completed = true;
                        if let Some(instance) = record.instance {
                            completed_instances.push(instance);
                        }
                    }
                    PlayMode::Periodic => {
                        record.playback.elapsed_seconds %= duration;
                    }
                }
            }
        }
        for instance in completed_instances {
            let _ = session.emit_host_event(
                instance,
                "effect.completed",
                None,
                Default::default(),
            );
        }
        Ok(changed)
    }

    pub fn command(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        operation: HostOperation,
        arguments: HostValues,
    ) -> Result<HostValues, String> {
        let target = match arguments.get("target") {
            Some(Value::Handle(RuntimeHandle::Object(handle))) => *handle,
            _ => return Err("特效宿主操作缺少有效目标句柄".into()),
        };
        let record = self
            .owners
            .get_mut(&target.owner)
            .ok_or_else(|| "特效目标所属运行宿主已失效".to_owned())?;
        if !record.mounted {
            return Err("特效运行宿主尚未挂载".into());
        }
        match operation {
            HostOperation::EffectPlay => {
                if record.self_object != Some(target) {
                    return Err("目标句柄不是有效的特效实例".into());
                }
                if record.playback.completed {
                    record.playback.elapsed_seconds = 0.0;
                    record.playback.completed = false;
                }
                record.playback.playing = true;
                record.playback.paused = false;
            }
            HostOperation::EffectPause => {
                if record.self_object != Some(target) {
                    return Err("目标句柄不是有效的特效实例".into());
                }
                record.playback.paused = true;
            }
            HostOperation::EffectStop => {
                if record.self_object != Some(target) {
                    return Err("目标句柄不是有效的特效实例".into());
                }
                record.playback.playing = false;
                record.playback.paused = false;
                record.playback.elapsed_seconds = 0.0;
                record.playback.completed = false;
            }
            HostOperation::EffectRestart => {
                if record.self_object != Some(target) {
                    return Err("目标句柄不是有效的特效实例".into());
                }
                record.playback.playing = true;
                record.playback.paused = false;
                record.playback.elapsed_seconds = 0.0;
                record.playback.completed = false;
            }
            HostOperation::EffectSetAnchorTransform => {
                let anchor_id = record
                    .anchors
                    .get(&target)
                    .cloned()
                    .ok_or_else(|| "目标句柄不是有效的特效锚点".to_owned())?;
                let translation = expect_vec3(&arguments, "translation")?;
                let rotation_euler_degrees = expect_vec3(&arguments, "rotation_euler_degrees")?;
                let scale = expect_vec3(&arguments, "scale")?;
                record.playback.anchor_transforms.insert(
                    anchor_id,
                    EffectAnchorTransformOverride {
                        translation,
                        rotation_euler_degrees,
                        scale,
                    },
                );
            }
            HostOperation::EffectSetEmitterEnabled => {
                let emitter_id = record
                    .emitters
                    .get(&target)
                    .cloned()
                    .ok_or_else(|| "目标句柄不是有效的特效发射器".to_owned())?;
                let value = match arguments.get("value") {
                    Some(Value::Bool(value)) => *value,
                    _ => return Err("effect.set_emitter_enabled 需要布尔参数 value".into()),
                };
                record.playback.emitter_enabled.insert(emitter_id, value);
            }
            HostOperation::EffectSetEmitterRate => {
                let emitter_id = record
                    .emitters
                    .get(&target)
                    .cloned()
                    .ok_or_else(|| "目标句柄不是有效的特效发射器".to_owned())?;
                let value = match arguments.get("value") {
                    Some(Value::Float(value)) if value.is_finite() && *value >= 0.0 => *value,
                    _ => return Err("effect.set_emitter_rate 需要非负有限浮点数 value".into()),
                };
                record.playback.emitter_rates.insert(emitter_id, value);
            }
            _ => return Err("不支持的特效宿主操作".into()),
        }
        Ok(HostValues::new())
    }
}

fn expect_vec3(arguments: &HostValues, name: &str) -> Result<[f64; 3], String> {
    match arguments.get(name) {
        Some(Value::Vector(v)) if v.iter().all(|c| c.is_finite()) => Ok(*v),
        _ => Err(format!("特效宿主操作需要有限三维向量参数 {name}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ApplicationRun,
        application_runtime_host::ApplicationRuntimeHost,
        driver::AdvanceOptions,
        prepared::{PlayerResourceDirectory, PlayerRunAsset, RuntimeEntryPolicy},
    };
    use blueprint::{
        CompiledBindingRequirement, CompiledEntry, CompiledHandler, CompiledProgram,
        DefinitionSourceKey, EntryKey, FrozenResourceRef, Graph, Node, NodeKind, ResolvedBinding,
        ResourceKind, ResourceVersion, ValueType,
    };
    use cell_3d::effects::ops::ParticlePreset;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use std::time::Duration;

    #[test]
    fn standalone_effect_runs_ready_commands_completed_and_closed() {
        let mut ids = SequenceIdGenerator::new(91_000_000);
        let project = ids.generate::<db::ProjectId>();
        let asset_id = ids.generate::<db::AssetId>();
        let slot_id = ids.generate();
        let def_id = ids.generate();
        let key = RuntimeAssetKey {
            asset: asset_id,
            pinned: None,
        };
        let mut effect = ParticlePreset::Fountain.build("Runtime FX");
        effect.play_mode = PlayMode::Once;
        effect.tick_rate = 100;
        effect.duration_ticks = 50; // 0.5s
        let anchor_id = effect.anchors[0].id.clone();
        let emitter_id = effect.emitters[0].id.clone();

        let endpoint_source = FrozenResourceRef {
            project: project.into_raw(),
            resource: asset_id.into_raw(),
            kind: ResourceKind::Effect,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [1; 32],
            },
        };
        let definition_source = DefinitionSourceKey {
            resource: endpoint_source,
            definition: def_id,
        };
        let binding_owner = BindingOwner {
            project: project.into_raw(),
            asset: asset_id.into_raw(),
            slot: slot_id,
        };

        let anchor_binding = ids.generate();
        let emitter_binding = ids.generate();
        let ready_var = ids.generate();
        let completed_var = ids.generate();
        let closed_var = ids.generate();

        let mut program = CompiledProgram::new(SourceOwner {
            project: project.into_raw(),
            resource: asset_id.into_raw(),
            definition: def_id,
        });
        program.definition_source = Some(definition_source);
        program.required_bindings.insert(
            anchor_binding,
            CompiledBindingRequirement::Local {
                object_kind: ObjectKind::EffectAnchor,
            },
        );
        program.required_bindings.insert(
            emitter_binding,
            CompiledBindingRequirement::Local {
                object_kind: ObjectKind::EffectEmitter,
            },
        );
        for spec in builtin_operation_specs() {
            if matches!(
                spec.operation,
                HostOperation::EffectSetAnchorTransform
                    | HostOperation::EffectSetEmitterEnabled
                    | HostOperation::EffectSetEmitterRate
            ) {
                program.required_specs.push(spec);
            }
        }
        program
            .variables
            .insert(ready_var, (ValueType::Int, Value::Int(0)));
        program
            .variables
            .insert(completed_var, (ValueType::Int, Value::Int(0)));
        program
            .variables
            .insert(closed_var, (ValueType::Int, Value::Int(0)));

        // Ready graph: set ready_var = 1, override emitter enabled = false, rate = 25.0, anchor translation = [1, 2, 3]
        let ready_graph_id = ids.generate();
        let ready_entry_key = EntryKey::Handler(ids.generate());
        let mut ready_graph = Graph::new();
        ready_graph.add_node(Node::new("begin", NodeKind::BeginPlay));
        ready_graph.add_node(Node::new("one", NodeKind::Const { value: Value::Int(1) }));
        ready_graph.add_node(Node::new(
            "set_ready",
            NodeKind::SetVariable {
                variable: ready_var,
                ty: ValueType::Int,
            },
        ));
        ready_graph.add_node(Node::new(
            "anchor_ref",
            NodeKind::GetBinding {
                binding: anchor_binding,
                ty: ValueType::Handle,
            },
        ));
        ready_graph.add_node(Node::new(
            "emitter_ref",
            NodeKind::GetBinding {
                binding: emitter_binding,
                ty: ValueType::Handle,
            },
        ));
        ready_graph.add_node(Node::new(
            "trans",
            NodeKind::Const {
                value: Value::Vector([1.0, 2.0, 3.0]),
            },
        ));
        ready_graph.add_node(Node::new(
            "rot",
            NodeKind::Const {
                value: Value::Vector([0.0, 45.0, 0.0]),
            },
        ));
        ready_graph.add_node(Node::new(
            "scale",
            NodeKind::Const {
                value: Value::Vector([2.0, 2.0, 2.0]),
            },
        ));
        ready_graph.add_node(Node::new(
            "set_anchor",
            NodeKind::HostCommand {
                operation: HostOperation::EffectSetAnchorTransform,
                inputs: BTreeMap::from([
                    ("target".into(), ValueType::Handle),
                    ("translation".into(), ValueType::Vector),
                    ("rotation_euler_degrees".into(), ValueType::Vector),
                    ("scale".into(), ValueType::Vector),
                ]),
                outputs: BTreeMap::new(),
            },
        ));
        ready_graph.add_node(Node::new(
            "false_val",
            NodeKind::Const {
                value: Value::Bool(false),
            },
        ));
        ready_graph.add_node(Node::new(
            "set_enabled",
            NodeKind::HostCommand {
                operation: HostOperation::EffectSetEmitterEnabled,
                inputs: BTreeMap::from([
                    ("target".into(), ValueType::Handle),
                    ("value".into(), ValueType::Bool),
                ]),
                outputs: BTreeMap::new(),
            },
        ));
        ready_graph.add_node(Node::new(
            "rate_val",
            NodeKind::Const {
                value: Value::Float(25.0),
            },
        ));
        ready_graph.add_node(Node::new(
            "set_rate",
            NodeKind::HostCommand {
                operation: HostOperation::EffectSetEmitterRate,
                inputs: BTreeMap::from([
                    ("target".into(), ValueType::Handle),
                    ("value".into(), ValueType::Float),
                ]),
                outputs: BTreeMap::new(),
            },
        ));
        ready_graph
            .connect_execution("begin", "then", "set_ready")
            .unwrap();
        ready_graph.connect("one", "out", "set_ready", "value").unwrap();
        ready_graph
            .connect_execution("set_ready", "then", "set_anchor")
            .unwrap();
        ready_graph
            .connect("anchor_ref", "out", "set_anchor", "target")
            .unwrap();
        ready_graph
            .connect("trans", "out", "set_anchor", "translation")
            .unwrap();
        ready_graph
            .connect("rot", "out", "set_anchor", "rotation_euler_degrees")
            .unwrap();
        ready_graph
            .connect("scale", "out", "set_anchor", "scale")
            .unwrap();
        ready_graph
            .connect_execution("set_anchor", "then", "set_enabled")
            .unwrap();
        ready_graph
            .connect("emitter_ref", "out", "set_enabled", "target")
            .unwrap();
        ready_graph
            .connect("false_val", "out", "set_enabled", "value")
            .unwrap();
        ready_graph
            .connect_execution("set_enabled", "then", "set_rate")
            .unwrap();
        ready_graph
            .connect("emitter_ref", "out", "set_rate", "target")
            .unwrap();
        ready_graph
            .connect("rate_val", "out", "set_rate", "value")
            .unwrap();
        program.graphs.insert(ready_graph_id, Arc::new(ready_graph));
        program.entries.insert(
            ready_entry_key,
            CompiledEntry {
                graph: ready_graph_id,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![],
            },
        );
        program.startup.push(ready_entry_key);

        // Completed handler: set completed_var = 1
        let completed_graph_id = ids.generate();
        let completed_entry = EntryKey::Handler(ids.generate());
        let completed_event = ids.generate();
        let mut completed_graph = Graph::new();
        completed_graph.add_node(Node::new("begin", NodeKind::BeginPlay));
        completed_graph.add_node(Node::new("one", NodeKind::Const { value: Value::Int(1) }));
        completed_graph.add_node(Node::new(
            "set_done",
            NodeKind::SetVariable {
                variable: completed_var,
                ty: ValueType::Int,
            },
        ));
        completed_graph
            .connect_execution("begin", "then", "set_done")
            .unwrap();
        completed_graph
            .connect("one", "out", "set_done", "value")
            .unwrap();
        program
            .graphs
            .insert(completed_graph_id, Arc::new(completed_graph));
        program.entries.insert(
            completed_entry,
            CompiledEntry {
                graph: completed_graph_id,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![],
            },
        );
        program.event_schemas.insert(completed_event, vec![]);
        program.handlers.push(CompiledHandler {
            event: completed_event,
            entry: completed_entry,
            order: 0,
            host_event: "effect.completed".into(),
            target: None,
        });

        // Closed handler: set closed_var = 1
        let closed_graph_id = ids.generate();
        let closed_entry = EntryKey::Handler(ids.generate());
        let closed_event = ids.generate();
        let mut closed_graph = Graph::new();
        closed_graph.add_node(Node::new("begin", NodeKind::BeginPlay));
        closed_graph.add_node(Node::new("one", NodeKind::Const { value: Value::Int(1) }));
        closed_graph.add_node(Node::new(
            "set_closed",
            NodeKind::SetVariable {
                variable: closed_var,
                ty: ValueType::Int,
            },
        ));
        closed_graph
            .connect_execution("begin", "then", "set_closed")
            .unwrap();
        closed_graph
            .connect("one", "out", "set_closed", "value")
            .unwrap();
        program
            .graphs
            .insert(closed_graph_id, Arc::new(closed_graph));
        program.entries.insert(
            closed_entry,
            CompiledEntry {
                graph: closed_graph_id,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![],
            },
        );
        program.event_schemas.insert(closed_event, vec![]);
        program.handlers.push(CompiledHandler {
            event: closed_event,
            entry: closed_entry,
            order: 0,
            host_event: "effect.closed".into(),
            target: None,
        });

        let plan = blueprint::InstanceBindingPlan {
            binding_owner,
            endpoint_source,
            definition_source,
            bindings: BTreeMap::from([
                (
                    anchor_binding,
                    ResolvedBinding::Local(OwnerLocalSource {
                        owner: binding_owner,
                        kind: ObjectKind::EffectAnchor,
                        object: effect_anchor_object_id(asset_id.into_raw(), &anchor_id),
                    }),
                ),
                (
                    emitter_binding,
                    ResolvedBinding::Local(OwnerLocalSource {
                        owner: binding_owner,
                        kind: ObjectKind::EffectEmitter,
                        object: effect_emitter_object_id(asset_id.into_raw(), &emitter_id),
                    }),
                ),
            ]),
            initial_values: Default::default(),
            variable_bindings: Default::default(),
            imports: Default::default(),
        };

        let input = Arc::new(PreparedPlayerInput {
            published_content_id: None,
            installation: None,
            library_catalog: Arc::new(crate::functions::builtin::catalog().to_vec()),
            function_libraries: Arc::default(),
            sync_functions: Arc::default(),
            frozen: Arc::new(PlayerResourceDirectory {
                project,
                root: key,
                assets: BTreeMap::from([(
                    key,
                    PlayerRunAsset {
                        key,
                        path: db::AssetPath::new("Effects/Test.fx").unwrap(),
                        kind: db::AssetKind::Custom("cell.effect".into()),
                        fingerprint: db::BlobId::for_bytes(b"fx"),
                        source: Some(endpoint_source),
                        logical_bytes: 0,
                    },
                )]),
                floating: BTreeMap::from([(asset_id, key)]),
            }),
            entry: cell_resources::RuntimeEntryKind::Effect,
            entry_policy: RuntimeEntryPolicy::StandaloneEffect,
            programs: BTreeMap::from([(key, Arc::new(program))]),
            binding_plans: BTreeMap::from([(key, plan)]),
            resources: vec![endpoint_source],
            library_types: vec![],
            scenes: BTreeMap::new(),
            effects: BTreeMap::from([(key, Arc::new(effect))]),
            ui_documents: BTreeMap::new(),
            constructor_overrides: BTreeMap::new(),
            resource_retention: Vec::new(),
            #[cfg(all(unix, not(target_arch = "wasm32")))]
            native_helper: None,
        });

        let ui = crate::ui::host::RuntimeUiHost::new(
            input.clone(),
            eui::WidgetFactoryRegistry::default(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            eui::Theme::default(),
        );
        let mut host = ApplicationRuntimeHost::new(input.clone(), ui).unwrap();
        let mut run = ApplicationRun::start(input, &mut host).unwrap();
        let owner = run.root_owner();
        let instance = run.root_instance().unwrap();

        let mut epochs = crate::functions::diagnostics::LibraryAdvanceDriver::default();
        epochs.begin_frame();
        run.drive_frame(
            &mut host,
            Duration::from_millis(600),
            AdvanceOptions::default(),
            epochs.work_epoch(),
        )
        .unwrap();
        epochs.end_frame();

        assert_eq!(run.session().variable(instance, ready_var).unwrap(), Value::Int(1));
        assert_eq!(
            run.session().variable(instance, completed_var).unwrap(),
            Value::Int(1)
        );
        let state = host.effect_host.playback_state(owner).unwrap();
        assert!(state.completed);
        assert!(!state.playing);
        assert_eq!(state.emitter_enabled.get(&emitter_id), Some(&false));
        assert_eq!(state.emitter_rates.get(&emitter_id), Some(&25.0));
        assert_eq!(
            state.anchor_transforms.get(&anchor_id).unwrap().translation,
            [1.0, 2.0, 3.0]
        );

        let report = run.session_mut().close_owner(owner, &mut host).unwrap();
        assert_eq!(report.handlers, 1);
        assert_eq!(report.faults, 0);
        assert!(host.effect_host.playback_state(owner).is_none());
    }
}
