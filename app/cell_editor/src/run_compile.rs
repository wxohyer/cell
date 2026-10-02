//! Compiles an authorized frozen closure; produces no author edits.
mod shared;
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
    /// Standalone Prefab is an explicit graph trial target, never a project main.
    Prefab,
}
pub struct PreparedRunInput {
    pub frozen: Arc<FrozenRunInput>,
    pub entry: RunEntryKind,
    pub programs: BTreeMap<FrozenAssetKey, Arc<CompiledProgram>>,
    pub binding_plans: BTreeMap<FrozenAssetKey, blueprint::InstanceBindingPlan>,
    pub resources: Vec<FrozenResourceRef>,
    pub compiler_fingerprint: db::BlobId,
    /// Prepared runtime sources from the same frozen closure. Payload reads are
    /// performed by the composition root after compilation, never by the VM.
    pub scenes: BTreeMap<FrozenAssetKey, Arc<crate::frozen_scene_input::PreparedSceneRuntimeInput>>,
    pub trial_graph: Option<crate::blueprint_actions::BlueprintEditContext>,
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
        AssetKind::Custom(name) if name == "blueprint_library" => ResourceKind::BlueprintLibrary,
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
    interfaces: &blueprint_editor::ResolvedPublicInterfaceCatalog,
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
    blueprint_editor::compile_program_with_interfaces(
        CompileProgramInput {
            owner: source,
            definition: &behavior.definition,
            initial_values: &behavior.slot.initial_values,
            bindings: &bindings,
            host_specs: specs,
            module,
        },
        interfaces,
    )
    .map(Arc::new)
    .map_err(|e| e.to_string())
}
const MAX_RUN_COMPILED_NODES: usize = 65_536;
/// Only declarations decoded from exact authorized frozen bodies enter this
/// catalog. A cached import signature or another version of the same asset is
/// never used as the target authority.
fn resolve_public_interfaces(
    input: &FrozenRunInput,
) -> Result<blueprint_editor::ResolvedPublicInterfaceCatalog, String> {
    let mut catalog = BTreeMap::new();
    for (key, asset) in &input.assets {
        let record = shared::read(input, asset)?;
        let definition = record.as_ref().map(|r| r.definition.clone());
        if let Some(definition) = definition {
            let resource = frozen_reference(input, key.asset, key.pinned)?;
            for export in &definition.interfaces {
                if export.kind == blueprint_editor::InterfaceKind::Task
                    && !record.as_ref().is_some_and(|r| r.modern)
                {
                    continue;
                }
                let qualified = blueprint_editor::QualifiedInterface {
                    project: input.project.into_raw(),
                    owner_asset: key.asset.into_raw(),
                    definition: definition.id,
                    export: export.id,
                };
                // Existing local functions may suspend, and incomplete exports
                // can still be authored. They are not a synchronous public ABI;
                // an actual import will fail exact catalog validation below.
                let Ok(mut signature) =
                    blueprint_editor::public_interface_signature(&definition, qualified)
                else {
                    continue;
                };
                if record.as_ref().is_some_and(|r| r.modern) {
                    let mut resolved =
                        shared::signature(input, resource, qualified, 0)?.declaration;
                    // This catalog serves only the unchanged legacy compiler.
                    // Same-source Inline scalar ABI retains its original wire;
                    // Shared code and M7 shapes require the formal plan path.
                    if record
                        .as_ref()
                        .is_some_and(|r| r.source.resource == resource)
                    {
                        let mut legacy = resolved.clone();
                        legacy.declaration_source = None;
                        if legacy.validate_legacy().is_ok() {
                            resolved = legacy;
                        }
                    }
                    signature = resolved;
                }
                if catalog.insert((resource, qualified), signature).is_some() {
                    return Err("冻结公开接口身份重复".into());
                }
                if catalog.len() > 16_384 {
                    return Err("运行公开接口目录超出预算".into());
                }
            }
        }
    }
    Ok(catalog)
}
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
    prepare_run_internal(input, specs, false)
}
pub fn prepare_graph_trial(
    input: Arc<FrozenRunInput>,
    specs: &[HostOperationSpec],
    context: crate::blueprint_actions::BlueprintEditContext,
) -> Result<PreparedRunInput, String> {
    prepare_graph_trial_from_entry(input, specs, context, None)
}
pub fn prepare_graph_trial_from_entry(
    input: Arc<FrozenRunInput>,
    specs: &[HostOperationSpec],
    context: crate::blueprint_actions::BlueprintEditContext,
    selected: Option<blueprint_editor::NodeId>,
) -> Result<PreparedRunInput, String> {
    if input.project != context.project
        || input.root.asset != context.asset
        || input.project_revision != context.project_revision
        || input
            .assets
            .get(&input.root)
            .and_then(|asset| asset.author_revision)
            != Some(context.document_revision)
    {
        return Err("图试跑来源版本已变化".into());
    }
    let mut prepared = prepare_run_internal(input, specs, true)?;
    let program = prepared
        .programs
        .get(&prepared.frozen.root)
        .ok_or("当前图没有行为程序")?;
    let graph = match context.graph {
        blueprint_editor::GraphTarget::LegacyMain => {
            if prepared.entry != RunEntryKind::Blueprint {
                return Err("旧图只能在独立 Blueprint 试跑".into());
            }
            let entry = program
                .startup
                .first()
                .and_then(|key| program.entries.get(key))
                .ok_or("旧图没有启动入口")?;
            entry.graph
        }
        blueprint_editor::GraphTarget::Definition { definition, graph } => {
            if program.owner.definition != definition {
                return Err("图试跑 Definition 来源不匹配".into());
            }
            graph
        }
    };
    let mut seen_entries = std::collections::BTreeSet::new();
    if selected.is_some_and(|node| {
        program.entries.iter().any(|(key, entry)| {
            entry.graph == graph
                && matches!(key, blueprint::EntryKey::Handler(_))
                && entry.node == format!("editor_{node}")
                && !entry.inputs.is_empty()
        })
    }) {
        return Err(
            "此事件带参数，单次触发目前仅支持零参数事件；请用“测试当前界面”操作控件触发它".into(),
        );
    }
    let entries = program
        .entries
        .iter()
        .filter_map(|(key, entry)| {
            (entry.graph == graph
                && matches!(key, blueprint::EntryKey::Handler(_))
                && entry.inputs.is_empty()
                && selected.is_none_or(|node| entry.node == format!("editor_{node}"))
                && seen_entries.insert((entry.graph, entry.node.clone())))
            .then_some(*key)
        })
        .collect::<Vec<_>>();
    if entries.len() != 1 {
        return Err(
            "请在零参数事件节点的右键菜单选择“触发此事件一次”；完整界面交互请用“测试当前界面”"
                .into(),
        );
    }
    let mut program = program.as_ref().clone();
    program.startup = entries;
    // Trial dispatches the selected entry once. Mount/Ready and later host events
    // must not trigger its handler again or execute other author graphs.
    program.handlers.clear();
    prepared
        .programs
        .insert(prepared.frozen.root, Arc::new(program));
    prepared.trial_graph = Some(context);
    Ok(prepared)
}
fn prepare_run_internal(
    input: Arc<FrozenRunInput>,
    specs: &[HostOperationSpec],
    allow_prefab: bool,
) -> Result<PreparedRunInput, String> {
    let root = input.assets.get(&input.root).ok_or("冻结入口缺失")?;
    let entry = match root.kind {
        AssetKind::Blueprint => RunEntryKind::Blueprint,
        AssetKind::Scene => RunEntryKind::Scene,
        AssetKind::Prefab if allow_prefab => RunEntryKind::Prefab,
        AssetKind::Custom(ref name) if name == "ui" => RunEntryKind::Ui,
        _ => return Err("运行入口类型不支持".into()),
    };
    let mut programs = BTreeMap::new();
    let mut binding_plans = BTreeMap::new();
    let mut code_cache = BTreeMap::new();
    let frozen_types = shared::frozen_types(&input)?;
    let interfaces = resolve_public_interfaces(&input)?;
    let mut compiled_budget = CompiledClosureBudget::default();
    for (key, asset) in &input.assets {
        let program = match asset.kind {
            AssetKind::Blueprint => {
                let adapter = blueprint_editor::BlueprintProjectAdapter::new();
                let header: serde_json::Value =
                    serde_json::from_slice(&asset.bytes).map_err(|e| e.to_string())?;
                if header["schema_version"] == 4 {
                    let document = blueprint_editor::decode_program(&asset.bytes)
                        .map_err(|e| e.to_string())?;
                    let (program, plan) = shared::compile_attachment(
                        &input,
                        asset,
                        &document.attachment,
                        blueprint_editor::LibraryHostKind::Blueprint,
                        CompileModuleKind::Blueprint {
                            main_graph: document.main_graph,
                        },
                        specs,
                        &frozen_types,
                        &mut code_cache,
                        Clone::clone,
                        |target| match *target {},
                    )?;
                    binding_plans.insert(*key, plan);
                    Some(program)
                } else if let Ok(document) = adapter.decode_definition(&asset.bytes) {
                    Some(compile(
                        &input,
                        asset,
                        &document.behavior,
                        CompileModuleKind::Blueprint {
                            main_graph: document.main_graph,
                        },
                        specs,
                        &interfaces,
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
                    if let Some(attachment) = &document.attachment {
                        let (program, plan) = shared::compile_attachment(
                            &input,
                            asset,
                            attachment,
                            blueprint_editor::LibraryHostKind::Ui,
                            CompileModuleKind::Ui,
                            specs,
                            &frozen_types,
                            &mut code_cache,
                            Clone::clone,
                            |target| Ok((ObjectKind::UiWidget, target.node().into_raw())),
                        )?;
                        binding_plans.insert(*key, plan);
                        Some(program)
                    } else {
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
                                    &interfaces,
                                    |resource| (resource.asset, resource.pinned_revision),
                                    |target| Ok((ObjectKind::UiWidget, target.node().into_raw())),
                                )
                            })
                            .transpose()?
                    }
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
                if let Some(attachment) = &scene.attachment {
                    let prefab = asset.kind == AssetKind::Prefab;
                    let (program, plan) = shared::compile_attachment(
                        &input,
                        asset,
                        attachment,
                        if prefab {
                            blueprint_editor::LibraryHostKind::Prefab
                        } else {
                            blueprint_editor::LibraryHostKind::Scene
                        },
                        if prefab {
                            CompileModuleKind::Prefab
                        } else {
                            CompileModuleKind::Scene
                        },
                        specs,
                        &frozen_types,
                        &mut code_cache,
                        |resource| cell_project::ProjectDomainAssetReference {
                            asset: resource.asset,
                            pinned_revision: resource.revision,
                            expected_kind: Some(resource.kind.clone()),
                        },
                        |target| {
                            Ok(match *target {
                                cell_3d::document::SceneBehaviorTarget::Entity { entity } => {
                                    (ObjectKind::Entity, entity.into_raw())
                                }
                                cell_3d::document::SceneBehaviorTarget::Component {
                                    component,
                                    ..
                                } => {
                                    let kind=if scene.components.get(&component).is_some_and(|c|matches!(c.kind,cell_3d::document::SceneComponentKind::Animator{..})){ObjectKind::Animator}else{ObjectKind::Component};
                                    (kind, component.into_raw())
                                }
                            })
                        },
                    )?;
                    binding_plans.insert(*key, plan);
                    Some(program)
                } else {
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
                            &interfaces,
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
            }
            _ => None,
        };
        if let Some(program) = program {
            if !programs
                .values()
                .any(|existing| Arc::ptr_eq(existing, &program))
            {
                compiled_budget.charge(&program)?;
            }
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
        "input":input.fingerprint,"project_revision":input.project_revision.value(),"compiler":"cell-program-v3","host_specs":format!("{specs:?}"),"resources":format!("{resources:?}"),
    })).map_err(|e|e.to_string())?);
    Ok(PreparedRunInput {
        frozen: input,
        entry,
        programs,
        binding_plans,
        resources,
        compiler_fingerprint,
        scenes: BTreeMap::new(),
        trial_graph: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn public_catalog_does_not_reject_existing_local_object_exports() {
        use cell_project::ProjectDomainAdapter;
        let mut ids = SequenceIdGenerator::new(16_200_000);
        let project = ids.generate();
        let asset = ids.generate();
        let key = FrozenAssetKey {
            asset,
            pinned: None,
        };
        let adapter = blueprint_editor::BlueprintProjectAdapter::definition_authoring();
        let mut document = adapter
            .decode_definition(&adapter.create_document(asset).unwrap())
            .unwrap();
        document
            .behavior
            .definition
            .interfaces
            .push(blueprint_editor::InterfaceDeclaration {
                id: ids.generate(),
                name: "Local object function".into(),
                kind: blueprint_editor::InterfaceKind::Function,
                graph: Some(document.main_graph),
                variable: None,
                event: None,
                inputs: vec![],
                outputs: vec![blueprint_editor::PortDeclaration {
                    id: ids.generate(),
                    name: "object".into(),
                    data_type: blueprint_editor::PinType::Object,
                }],
            });
        let bytes = adapter.encode_definition(&document).unwrap();
        let fingerprint = db::BlobId::for_bytes(&bytes);
        let input = FrozenRunInput {
            project,
            project_revision: cell_project::ProjectRevision::new(1),
            root: key,
            policy: crate::run_input::RunReadPolicy::ConfirmedAuthor,
            assets: BTreeMap::from([(
                key,
                FrozenRunAsset {
                    key,
                    path: db::AssetPath::new("Blueprints/Main.cellbp").unwrap(),
                    kind: AssetKind::Blueprint,
                    domain: "cell.blueprint".into(),
                    saved_revision: None,
                    author_revision: Some(1),
                    dirty: true,
                    bytes: Arc::new(bytes),
                    fingerprint,
                    references: vec![],
                    blobs: Default::default(),
                },
            )]),
            fingerprint,
            floating: BTreeMap::from([(asset, key)]),
            payload_bytes_limit: 1024 * 1024,
            author_cursor: None,
        };
        assert!(resolve_public_interfaces(&input).unwrap().is_empty());
    }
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

#[cfg(test)]
#[path = "run_compile/shared_tests.rs"]
mod shared_tests;
