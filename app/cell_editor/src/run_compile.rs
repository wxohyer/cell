//! Compiles an authorized frozen closure; produces no author edits.
use crate::run_input::{FrozenAssetKey, FrozenRunAsset, FrozenRunInput};
use blueprint::{
    CompiledBinding, CompiledProgram, FrozenResourceRef, HostOperationSpec, LocalSource,
    ObjectKind, ResourceKind, ResourceVersion, SourceOwner,
};
use blueprint_editor::{BlueprintDefinition, CompileModuleKind, CompileProgramInput};
use db::AssetKind;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunEntryKind {
    Blueprint,
    Ui,
    Scene,
}
pub struct PreparedRunInput {
    pub frozen: Arc<FrozenRunInput>,
    pub entry: RunEntryKind,
    pub programs: BTreeMap<FrozenAssetKey, Arc<CompiledProgram>>,
    pub resources: Vec<FrozenResourceRef>,
    pub compiler_fingerprint: db::BlobId,
}
fn resource_kind(kind: &AssetKind) -> Result<ResourceKind, String> {
    Ok(match kind {
        AssetKind::Blueprint => ResourceKind::Blueprint,
        AssetKind::Scene => ResourceKind::Scene,
        AssetKind::Prefab => ResourceKind::Prefab,
        AssetKind::Model => ResourceKind::Model,
        AssetKind::Material => ResourceKind::Material,
        AssetKind::Texture => ResourceKind::Texture,
        AssetKind::Animation => ResourceKind::Animation,
        AssetKind::Custom(name) if name == "ui" => ResourceKind::Ui,
        AssetKind::Custom(name) if name == "cell.effect" => ResourceKind::Effect,
        AssetKind::Custom(name) if name == "gaussian-splat" => ResourceKind::Gaussian,
        _ => return Err("该资源没有运行引用类型".into()),
    })
}
pub fn frozen_reference(
    input: &FrozenRunInput,
    asset: db::AssetId,
    pin: Option<db::AssetRevisionId>,
) -> Result<FrozenResourceRef, String> {
    let key = FrozenAssetKey { asset, pinned: pin };
    let resource = input
        .assets
        .get(&key)
        .or_else(|| {
            // Published runs resolve floating source references to their frozen saved version.
            if pin.is_none() && input.policy == crate::run_input::RunReadPolicy::SavedPublished {
                input
                    .floating
                    .get(&asset)
                    .and_then(|key| input.assets.get(key))
            } else {
                None
            }
        })
        .ok_or("资源引用不在冻结运行闭包")?;
    let version = if let Some(revision) = resource.key.pinned.or_else(|| {
        if resource.author_revision.is_none() {
            resource.saved_revision
        } else {
            None
        }
    }) {
        ResourceVersion::Published {
            revision: revision.into_raw(),
        }
    } else {
        ResourceVersion::Author {
            project_revision: input.project_revision.value(),
            document_revision: resource.author_revision.ok_or("冻结作者修订缺失")?,
            fingerprint: *resource.fingerprint.as_bytes(),
        }
    };
    Ok(FrozenResourceRef {
        project: input.project.into_raw(),
        resource: asset.into_raw(),
        kind: resource_kind(&resource.kind)?,
        version,
    })
}
fn owner(
    input: &FrozenRunInput,
    asset: &FrozenRunAsset,
    definition: &BlueprintDefinition,
) -> SourceOwner {
    SourceOwner {
        project: input.project.into_raw(),
        resource: asset.key.asset.into_raw(),
        definition: definition.id,
    }
}
fn compile<R, L>(
    input: &FrozenRunInput,
    asset: &FrozenRunAsset,
    behavior: &blueprint_editor::EmbeddedBehavior<R, L>,
    module: CompileModuleKind,
    specs: &[HostOperationSpec],
    resource: impl Fn(&R) -> (db::AssetId, Option<db::AssetRevisionId>),
    local: impl Fn(&L) -> Result<(ObjectKind, cell_id::CellId), String>,
) -> Result<Arc<CompiledProgram>, String> {
    let source = owner(input, asset, &behavior.definition);
    let mut bindings = BTreeMap::new();
    for (id, reference) in &behavior.slot.resources {
        let (resource, pin) = resource(reference);
        bindings.insert(
            *id,
            CompiledBinding::Resource(frozen_reference(input, resource, pin)?),
        );
    }
    for (id, target) in &behavior.slot.targets {
        let (kind, object) = local(target)?;
        bindings.insert(
            *id,
            CompiledBinding::Local(LocalSource {
                owner: source,
                kind,
                object,
            }),
        );
    }
    blueprint_editor::compile_program(CompileProgramInput {
        owner: source,
        definition: &behavior.definition,
        initial_values: &behavior.slot.initial_values,
        bindings: &bindings,
        host_specs: specs,
        module,
    })
    .map(Arc::new)
    .map_err(|e| e.to_string())
}
const MAX_RUN_COMPILED_NODES: usize = 65_536;
const MAX_RUN_COMPILED_PINS: usize = 262_144;
#[derive(Default)]
struct CompiledClosureBudget {
    nodes: usize,
    pins: usize,
}
impl CompiledClosureBudget {
    fn charge(&mut self, program: &CompiledProgram) -> Result<(), String> {
        for graph in program.graphs.values() {
            self.nodes = self
                .nodes
                .checked_add(graph.nodes.len())
                .ok_or("运行程序节点计数溢出")?;
            for node in graph.nodes.values() {
                self.pins = self
                    .pins
                    .checked_add(node.input_types.len() + node.output_types.len())
                    .ok_or("运行程序引脚计数溢出")?;
            }
        }
        if self.nodes > MAX_RUN_COMPILED_NODES || self.pins > MAX_RUN_COMPILED_PINS {
            return Err("冻结运行闭包的累计程序节点/引脚超出预算".into());
        }
        Ok(())
    }
}
pub fn prepare_run(
    input: Arc<FrozenRunInput>,
    specs: &[HostOperationSpec],
) -> Result<PreparedRunInput, String> {
    let root = input.assets.get(&input.root).ok_or("冻结入口缺失")?;
    let entry = match root.kind {
        AssetKind::Blueprint => RunEntryKind::Blueprint,
        AssetKind::Scene => RunEntryKind::Scene,
        AssetKind::Custom(ref name) if name == "ui" => RunEntryKind::Ui,
        _ => return Err("运行入口类型不支持".into()),
    };
    let mut programs = BTreeMap::new();
    let mut compiled_budget = CompiledClosureBudget::default();
    for (key, asset) in &input.assets {
        let program = match asset.kind {
            AssetKind::Blueprint => {
                let adapter = blueprint_editor::BlueprintProjectAdapter::new();
                if let Ok(document) = adapter.decode_definition(&asset.bytes) {
                    Some(compile(
                        &input,
                        asset,
                        &document.behavior,
                        CompileModuleKind::Blueprint {
                            main_graph: document.main_graph,
                        },
                        specs,
                        |resource| (resource.asset, resource.pinned_revision),
                        |target| match *target {},
                    )?)
                } else {
                    let editor = adapter.decode(&asset.bytes).map_err(|e| e.to_string())?;
                    Some(Arc::new(
                        blueprint_editor::compile_legacy_program(
                            input.project.into_raw(),
                            key.asset.into_raw(),
                            &editor,
                        )
                        .map_err(|e| e.to_string())?,
                    ))
                }
            }
            AssetKind::Custom(ref name) if name == "ui" => {
                let adapter = ui_editor::UiProjectAdapter::behavior_authoring();
                let header: serde_json::Value =
                    serde_json::from_slice(&asset.bytes).map_err(|e| e.to_string())?;
                if header["schema_version"].as_u64() == Some(2) {
                    adapter.decode(&asset.bytes).map_err(|e| e.to_string())?;
                    None
                } else {
                    let document = adapter
                        .decode_layout(&asset.bytes)
                        .map_err(|e| e.to_string())?;
                    document
                        .behavior
                        .as_ref()
                        .map(|behavior| {
                            compile(
                                &input,
                                asset,
                                behavior,
                                CompileModuleKind::Ui,
                                specs,
                                |resource| (resource.asset, resource.pinned_revision),
                                |target| Ok((ObjectKind::UiWidget, target.node().into_raw())),
                            )
                        })
                        .transpose()?
                }
            }
            AssetKind::Scene | AssetKind::Prefab => {
                let prefab = asset.kind == AssetKind::Prefab;
                let scene = if prefab {
                    scene_editor::PrefabProjectAdapter::new_behavior()
                        .decode(&asset.bytes)
                        .map_err(|e| e.to_string())?
                        .scene
                } else {
                    scene_editor::SceneProjectAdapter::new_behavior()
                        .decode(&asset.bytes)
                        .map_err(|e| e.to_string())?
                };
                scene
                    .behavior
                    .as_ref()
                    .map(|behavior| {
                        compile(
                            &input,
                            asset,
                            behavior,
                            if prefab {
                                CompileModuleKind::Prefab
                            } else {
                                CompileModuleKind::Scene
                            },
                            specs,
                            |resource| (resource.asset, resource.revision),
                            |target| {
                                Ok(match *target {
                                    cell_3d::document::SceneBehaviorTarget::Entity { entity } => {
                                        (ObjectKind::Entity, entity.into_raw())
                                    }
                                    cell_3d::document::SceneBehaviorTarget::Component {
                                        component,
                                        ..
                                    } => {
                                        let kind = if scene.components.get(&component).is_some_and(
                                            |component| {
                                                matches!(
                                                    component.kind,
                                                    cell_3d::document::SceneComponentKind::Animator { .. }
                                                )
                                            },
                                        ) {
                                            ObjectKind::Animator
                                        } else {
                                            ObjectKind::Component
                                        };
                                        (kind, component.into_raw())
                                    }
                                })
                            },
                        )
                    })
                    .transpose()?
            }
            _ => None,
        };
        if let Some(program) = program {
            compiled_budget.charge(&program)?;
            programs.insert(*key, program);
        }
    }
    let resources = input
        .assets
        .iter()
        .filter(|(_, asset)| resource_kind(&asset.kind).is_ok())
        .map(|(key, _)| frozen_reference(&input, key.asset, key.pinned))
        .collect::<Result<Vec<_>, _>>()?;
    let compiler_fingerprint=db::BlobId::for_bytes(&serde_json::to_vec(&serde_json::json!({
        "input":input.fingerprint,"project_revision":input.project_revision.value(),"compiler":"cell-program-v1","host_specs":format!("{specs:?}"),"resources":format!("{resources:?}"),
    })).map_err(|e|e.to_string())?);
    Ok(PreparedRunInput {
        frozen: input,
        entry,
        programs,
        resources,
        compiler_fingerprint,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn cumulative_program_nodes_and_pins_have_a_whole_run_budget() {
        let mut ids = SequenceIdGenerator::new(16_000_000);
        let mut program = CompiledProgram::new(SourceOwner {
            project: ids.next_raw(),
            resource: ids.next_raw(),
            definition: ids.generate(),
        });
        let mut graph = blueprint::Graph::new();
        graph.add_node(blueprint::Node::new(
            "value",
            blueprint::NodeKind::Const {
                value: blueprint::Value::Int(1),
            },
        ));
        program.graphs.insert(ids.generate(), Arc::new(graph));
        let mut nodes = CompiledClosureBudget {
            nodes: MAX_RUN_COMPILED_NODES - 1,
            pins: 0,
        };
        nodes.charge(&program).unwrap();
        assert!(nodes.charge(&program).is_err());
        let mut pins = CompiledClosureBudget {
            nodes: 0,
            pins: MAX_RUN_COMPILED_PINS,
        };
        assert!(pins.charge(&program).is_err());
    }
}
