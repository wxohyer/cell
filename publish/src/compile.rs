//! Compiles an authorized frozen closure; produces no author edits.
#[doc(hidden)]
pub mod shared;
use crate::input::{FrozenAssetKey, FrozenRunAsset, FrozenRunInput};
use blueprint::{
    CompiledProgram, FrozenResourceRef, HostOperationSpec, ObjectKind, ResourceKind,
    ResourceVersion, SourceOwner,
};
use blueprint_editor::{BlueprintDefinition, CompileModuleKind};
use db::AssetKind;
use std::{collections::BTreeMap, sync::Arc};

pub use cell_resources::RuntimeEntryKind as RunEntryKind;
pub struct CompiledRunInput {
    pub library_catalog: Arc<Vec<blueprint_editor::LibraryCatalogEntry>>,
    pub frozen: Arc<FrozenRunInput>,
    pub entry: RunEntryKind,
    pub programs: BTreeMap<FrozenAssetKey, Arc<CompiledProgram>>,
    pub binding_plans: BTreeMap<FrozenAssetKey, blueprint::InstanceBindingPlan>,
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
        AssetKind::Audio => ResourceKind::Audio,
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
            if pin.is_none() && input.policy == crate::input::RunReadPolicy::SavedPublished {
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
const MAX_RUN_COMPILED_NODES: usize = 65_536;
/// Bound public declarations resolved from exact authorized frozen bodies before compilation.
/// Import contracts are resolved by `shared::compile`; no concrete compatibility catalog is built.
fn validate_public_interface_budget(
    input: &FrozenRunInput,
    catalog: &[blueprint_editor::LibraryCatalogEntry],
) -> Result<(), String> {
    let mut interfaces = std::collections::BTreeSet::new();
    for (key, asset) in &input.assets {
        let record = shared::read(input, asset)?;
        let definition = record.as_ref().map(|r| r.definition.clone());
        if let Some(definition) = definition {
            let resource = frozen_reference(input, key.asset, key.pinned)?;
            for export in &definition.interfaces {
                let qualified = blueprint_editor::QualifiedInterface {
                    project: input.project.into_raw(),
                    owner_asset: key.asset.into_raw(),
                    definition: definition.id,
                    export: export.id,
                };
                // Existing local functions may suspend, and incomplete exports
                // can still be authored. They are not a synchronous public ABI;
                // an actual import will fail exact catalog validation below.
                if shared::signature(input, catalog, resource, qualified, 0).is_err() {
                    continue;
                }
                if !interfaces.insert((resource, qualified)) {
                    return Err("冻结公开接口身份重复".into());
                }
                if interfaces.len() > 16_384 {
                    return Err("运行公开接口目录超出预算".into());
                }
            }
        }
    }
    Ok(())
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
    builtin_catalog: &[blueprint_editor::LibraryCatalogEntry],
) -> Result<CompiledRunInput, String> {
    prepare_run_internal(input, specs, builtin_catalog, false, None)
}
/// Device-independent author selection. No editor cursor, Widget or menu state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TrialSelection {
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    pub project_revision: cell_project::ProjectRevision,
    pub document_revision: u64,
    pub definition: blueprint_editor::DefinitionId,
    pub graph: blueprint_editor::GraphId,
    pub selected: Option<blueprint_editor::NodeId>,
}
pub fn prepare_graph_trial(
    input: Arc<FrozenRunInput>,
    specs: &[HostOperationSpec],
    builtin_catalog: &[blueprint_editor::LibraryCatalogEntry],
    context: TrialSelection,
) -> Result<CompiledRunInput, String> {
    prepare_trial(input, specs, builtin_catalog, context, false)
}

pub fn prepare_interactive_graph_trial(
    input: Arc<FrozenRunInput>,
    specs: &[HostOperationSpec],
    builtin_catalog: &[blueprint_editor::LibraryCatalogEntry],
    context: TrialSelection,
) -> Result<CompiledRunInput, String> {
    prepare_trial(input, specs, builtin_catalog, context, true)
}

fn prepare_trial(
    input: Arc<FrozenRunInput>,
    specs: &[HostOperationSpec],
    builtin_catalog: &[blueprint_editor::LibraryCatalogEntry],
    context: TrialSelection,
    allow_input: bool,
) -> Result<CompiledRunInput, String> {
    let selected = context.selected;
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
    let interactive = allow_input && input.assets[&input.root].kind == AssetKind::Blueprint;
    let mut prepared = prepare_run_internal(
        input,
        specs,
        builtin_catalog,
        true,
        Some((context, interactive)),
    )?;
    let program = prepared
        .programs
        .get(&prepared.frozen.root)
        .ok_or("当前图没有行为程序")?;
    if program.owner.definition != context.definition {
        return Err("图试跑 Definition 来源不匹配".into());
    }
    if interactive
        && program.handlers.iter().any(|handler| {
            blueprint_editor::BlueprintInputEvent::from_host_event(&handler.host_event).is_some()
        })
    {
        return Ok(prepared);
    }
    let graph = context.graph;
    let mut seen_entries = std::collections::BTreeSet::new();
    let entries = program.entries.iter().filter(|(key, entry)| {
        entry.graph == graph
            && (matches!(key, blueprint::EntryKey::Handler(_))
                || interactive
                    && matches!(
                        key,
                        blueprint::EntryKey::Function(_) | blueprint::EntryKey::Task(_)
                    ))
            && program
                .sources
                .nodes
                .get(&(graph, entry.node.clone()))
                .and_then(|source| source.node)
                .is_some_and(|node| {
                    // The primary authored entry is Pressed for a two-phase Input Event.
                    selected.is_none_or(|selected| selected == node)
                        && entry.node == format!("editor_{node}")
                })
    });
    if selected.is_some() && entries.clone().any(|(_, entry)| !entry.inputs.is_empty()) {
        return Err(
            "此事件带参数，单次触发目前仅支持零参数事件；请用“测试当前界面”操作控件触发它".into(),
        );
    }
    let entries = entries
        .filter_map(|(key, entry)| {
            (entry.inputs.is_empty() && seen_entries.insert((entry.graph, entry.node.clone())))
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
    Ok(prepared)
}
fn prepare_run_internal(
    input: Arc<FrozenRunInput>,
    specs: &[HostOperationSpec],
    builtin_catalog: &[blueprint_editor::LibraryCatalogEntry],
    allow_prefab: bool,
    trial: Option<(TrialSelection, bool)>,
) -> Result<CompiledRunInput, String> {
    let root = input.assets.get(&input.root).ok_or("冻结入口缺失")?;
    let entry = match root.kind {
        AssetKind::Blueprint => RunEntryKind::Blueprint,
        AssetKind::Scene => RunEntryKind::Scene,
        AssetKind::Prefab if allow_prefab => RunEntryKind::Prefab,
        AssetKind::Custom(ref name) if name == "ui" => RunEntryKind::Ui,
        AssetKind::Custom(ref name) if name == "cell.effect" && allow_prefab => {
            RunEntryKind::Effect
        }
        _ => return Err("运行入口类型不支持".into()),
    };
    let mut catalog = builtin_catalog.to_vec();
    catalog.extend(crate::catalog::catalog_from_frozen(&input)?);
    let library_catalog = Arc::new(catalog);
    let mut programs = BTreeMap::new();
    let mut binding_plans = BTreeMap::new();
    let mut code_cache = BTreeMap::new();
    let frozen_types = shared::frozen_types(&input)?;
    validate_public_interface_budget(&input, &library_catalog)?;
    let mut compiled_budget = CompiledClosureBudget::default();
    let mut surface_targets = BTreeMap::<FrozenAssetKey, std::collections::BTreeSet<_>>::new();
    for (key, asset) in &input.assets {
        let trial_entry = trial
            .filter(|_| *key == input.root)
            .map(|(context, interactive)| (context.graph, context.selected, interactive));
        let program = match asset.kind {
            AssetKind::Blueprint => {
                let document =
                    blueprint_editor::decode_program(&asset.bytes).map_err(|e| e.to_string())?;
                let (program, plan) = shared::compile_attachment(
                    shared::AttachmentCompileContext {
                        input: &input,
                        specs,
                        library_catalog: &library_catalog,
                        table: &frozen_types,
                        cache: &mut code_cache,
                        trial: trial_entry,
                    },
                    asset,
                    &document.attachment,
                    blueprint_editor::LibraryHostKind::Blueprint,
                    CompileModuleKind::Blueprint {
                        main_graph: document.main_graph,
                    },
                    Clone::clone,
                    |target| match *target {},
                )?;
                binding_plans.insert(*key, plan);
                Some(program)
            }
            AssetKind::Custom(ref name) if name == "ui" => {
                let adapter = ui_editor::UiProjectAdapter::new();
                let document = adapter
                    .decode_layout(&asset.bytes)
                    .map_err(|e| e.to_string())?;
                if let Some(attachment) = &document.attachment {
                    let (program, plan) = shared::compile_attachment(
                        shared::AttachmentCompileContext {
                            input: &input,
                            specs,
                            library_catalog: &library_catalog,
                            table: &frozen_types,
                            cache: &mut code_cache,
                            trial: trial_entry,
                        },
                        asset,
                        attachment,
                        blueprint_editor::LibraryHostKind::Ui,
                        CompileModuleKind::Ui,
                        Clone::clone,
                        |target| Ok((ObjectKind::UiWidget, target.node().into_raw())),
                    )?;
                    if !document.plot_curves.is_empty() {
                        let prepared = blueprint::PreparedProgram::prepare(program.clone())
                            .map_err(|e| e.to_string())?;
                        for curve in &document.plot_curves {
                            if curve.behavior_slot != plan.binding_owner.slot
                                || curve.definition != plan.definition_source.definition
                                || curve.parameters.values().any(|variable| {
                                    !program
                                        .variables
                                        .get(variable)
                                        .is_some_and(|(ty, _)| *ty == blueprint::ValueType::Float)
                                })
                            {
                                return Err("Plot binding does not match the exact compiled behavior instance".into());
                            }
                            let checked = blueprint::checked_numeric_function(
                                prepared.clone(),
                                blueprint::NumericFunctionSelector {
                                    function: curve.function,
                                    x: curve.x,
                                    y: curve.y,
                                    valid: curve.valid,
                                },
                            )
                            .map_err(|e| e.to_string())?;
                            if checked
                                .parameters()
                                .iter()
                                .copied()
                                .collect::<std::collections::BTreeSet<_>>()
                                != curve.parameters.keys().copied().collect()
                            {
                                return Err("Plot function parameter signature differs from the author binding".into());
                            }
                        }
                    }
                    binding_plans.insert(*key, plan);
                    Some(program)
                } else {
                    None
                }
            }
            AssetKind::Scene | AssetKind::Prefab => {
                let prefab = asset.kind == AssetKind::Prefab;
                let scene = if prefab {
                    scene_editor::PrefabProjectAdapter::new()
                        .decode(&asset.bytes)
                        .map_err(|e| e.to_string())?
                        .scene
                } else {
                    scene_editor::SceneProjectAdapter::new()
                        .decode(&asset.bytes)
                        .map_err(|e| e.to_string())?
                };
                for component in scene.components.values() {
                    let cell_3d::document::SceneComponentKind::UiSurface(surface) = &component.kind
                    else {
                        continue;
                    };
                    let Some(source) = surface.source else {
                        continue;
                    };
                    let reference = frozen_reference(&input, source.asset, source.revision)?;
                    if reference.kind != ResourceKind::Ui {
                        return Err(format!("UI 表面 {} 的资源不是 UI", component.id));
                    }
                    let asset = shared::asset_for_reference(&input, reference)?;
                    if let Some(node) = surface.node {
                        surface_targets.entry(asset.key).or_default().insert(node);
                    }
                }
                if let Some(attachment) = &scene.attachment {
                    let prefab = asset.kind == AssetKind::Prefab;
                    let (program, plan) = shared::compile_attachment(
                        shared::AttachmentCompileContext {
                            input: &input,
                            specs,
                            library_catalog: &library_catalog,
                            table: &frozen_types,
                            cache: &mut code_cache,
                            trial: trial_entry,
                        },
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
                                    let kind = match scene
                                        .components
                                        .get(&component)
                                        .map(|c| &c.kind)
                                    {
                                        Some(cell_3d::document::SceneComponentKind::Animator {
                                            ..
                                        }) => ObjectKind::Animator,
                                        Some(
                                            cell_3d::document::SceneComponentKind::AudioSource(_),
                                        ) => ObjectKind::AudioSource,
                                        _ => ObjectKind::Component,
                                    };
                                    (kind, component.into_raw())
                                }
                            })
                        },
                    )?;
                    binding_plans.insert(*key, plan);
                    Some(program)
                } else {
                    None
                }
            }
            AssetKind::Custom(ref name) if name == "cell.effect" => {
                let document = scene_editor::EffectAdapter::new()
                    .decode(&asset.bytes)
                    .map_err(|e| e.to_string())?;
                let cell_3d::asset::AssetData::Effect(effect) = &document.data else {
                    return Err("期望 cell.effect 描述文档".into());
                };
                if let Some(attachment) = &effect.attachment {
                    let owner = asset.key.asset.into_raw();
                    let (program, plan) = shared::compile_attachment(
                        shared::AttachmentCompileContext {
                            input: &input,
                            specs,
                            library_catalog: &library_catalog,
                            table: &frozen_types,
                            cache: &mut code_cache,
                            trial: trial_entry,
                        },
                        asset,
                        attachment,
                        blueprint_editor::LibraryHostKind::Effect,
                        CompileModuleKind::Effect,
                        |resource| cell_project::ProjectDomainAssetReference {
                            asset: resource.asset,
                            pinned_revision: resource.revision,
                            expected_kind: Some(resource.kind.clone()),
                        },
                        |target| {
                            let kind = match target {
                                cell_3d::effects::EffectBehaviorTarget::Anchor { .. } => {
                                    ObjectKind::EffectAnchor
                                }
                                cell_3d::effects::EffectBehaviorTarget::Emitter { .. } => {
                                    ObjectKind::EffectEmitter
                                }
                                cell_3d::effects::EffectBehaviorTarget::ParticleSystem { .. } => {
                                    ObjectKind::EffectParticleSystem
                                }
                                cell_3d::effects::EffectBehaviorTarget::FireSimulation { .. } => {
                                    ObjectKind::EffectFireSimulation
                                }
                                cell_3d::effects::EffectBehaviorTarget::FireEmitter { .. } => {
                                    ObjectKind::EffectFireEmitter
                                }
                            };
                            Ok((kind, target.runtime_object_id(owner)))
                        },
                    )?;
                    binding_plans.insert(*key, plan);
                    Some(program)
                } else {
                    None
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
    for (key, targets) in surface_targets {
        let adapter = ui_editor::UiProjectAdapter::new();
        let document = adapter
            .decode_layout(&input.assets[&key].bytes)
            .map_err(|e| e.to_string())?;
        adapter
            .validate_surface_targets(&document, targets)
            .map_err(|e| e.to_string())?;
    }
    let resources = input
        .assets
        .iter()
        .filter(|(_, asset)| resource_kind(&asset.kind).is_ok())
        .map(|(key, _)| frozen_reference(&input, key.asset, key.pinned))
        .collect::<Result<Vec<_>, _>>()?;
    let compiler_fingerprint=db::BlobId::for_bytes(&serde_json::to_vec(&serde_json::json!({
        "input":input.fingerprint,"project_revision":input.project_revision.value(),"compiler":"cell-program-v5","library_refs":library_catalog.iter().map(|entry|&entry.reference).collect::<Vec<_>>(),"trial":format!("{trial:?}"),"host_specs":format!("{specs:?}"),"resources":format!("{resources:?}"),
    })).map_err(|e|e.to_string())?);
    Ok(CompiledRunInput {
        library_catalog,
        frozen: input,
        entry,
        programs,
        binding_plans,
        resources,
        compiler_fingerprint,
    })
}

/// Compile one UI resource mount initializer against its exact frozen public ABI.
pub fn constructor_overrides(
    input: &CompiledRunInput,
    key: FrozenAssetKey,
    properties: &BTreeMap<blueprint_editor::ExportId, cell_ui::UiConstructorProperty>,
) -> Result<BTreeMap<blueprint_editor::VariableId, blueprint::Value>, String> {
    if properties.is_empty() {
        return Ok(BTreeMap::new());
    }
    let program = input.programs.get(&key).ok_or("资源构造属性缺少行为程序")?;
    let mut overrides = BTreeMap::new();
    for (export, property) in properties {
        let actual = program
            .public_interfaces
            .get(export)
            .ok_or("构造属性不是目标资源公开接口")?;
        let blueprint::CompiledPublicImplementation::Property { variable } = actual.implementation
        else {
            return Err("构造属性仅允许声明的变量公开Property".into());
        };
        if property.signature.qualified.owner_asset != key.asset.into_raw()
            || actual.signature.kind != blueprint_editor::InterfaceKind::Property
            || actual.signature.inputs.len() != 1
            || actual.signature.outputs.len() != 1
        {
            return Err("构造属性的冻结公开签名或可写能力不匹配".into());
        }
        // A floating author cache is resolved to an exact saved source at
        // publication. Reuse the same strict cache/source validation as imports,
        // rather than comparing author None pins to runtime Some pins literally.
        let signature = program
            .public_signatures
            .get(export)
            .ok_or("构造属性缺少类型化公开签名")?;
        if signature.declaration != actual.signature {
            return Err("构造属性公开声明与编译合同不匹配".into());
        }
        shared::validate_cache(&property.signature, signature)
            .map_err(|_| "构造属性的冻结公开签名或可写能力不匹配".to_owned())?;
        let expected = &program
            .variables
            .get(&variable)
            .ok_or("构造属性变量不存在")?
            .0;
        let value = blueprint_editor::typed_compiler::compile_public_literal(
            &program.types,
            signature,
            &property.value,
            expected,
        )
        .map_err(|error| error.to_string())?;
        if overrides.insert(variable, value).is_some() {
            return Err("多个构造属性覆盖相同变量".into());
        }
    }
    Ok(overrides)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn public_catalog_does_not_reject_existing_local_object_exports() {
        use cell_project::{ProjectCreationTemplate, ProjectTemplateAsset};
        let mut ids = SequenceIdGenerator::new(16_200_000);
        let project = ids.generate();
        let asset = ids.generate();
        let key = FrozenAssetKey {
            asset,
            pinned: None,
        };
        let path = db::AssetPath::new("Blueprints/Main.cellbp").unwrap();
        let template = blueprint_editor::BlueprintCreationTemplate::new(
            "cell.publish.local-object",
            vec![ProjectTemplateAsset {
                kind: AssetKind::Blueprint,
                path: path.clone(),
                display_name: "Main".into(),
            }],
        )
        .unwrap();
        let mut document =
            blueprint_editor::decode_program(&template.create_document(0, asset).unwrap()).unwrap();
        let callable = ids.generate();
        document
            .attachment
            .inline_definition_mut()
            .unwrap()
            .graphs
            .push(blueprint_editor::GraphDefinition {
                id: callable,
                name: "Local object callable".into(),
                locals: Vec::new(),
                data: Default::default(),
            });
        document
            .attachment
            .inline_definition_mut()
            .unwrap()
            .interfaces
            .push(blueprint_editor::InterfaceDeclaration {
                purity: Default::default(),
                visibility: Default::default(),
                id: ids.generate(),
                name: "Local object function".into(),
                kind: blueprint_editor::InterfaceKind::Function,
                graph: Some(callable),
                variable: None,
                event: None,
                inputs: vec![],
                outputs: vec![blueprint_editor::PortDeclaration {
                    id: ids.generate(),
                    name: "object".into(),
                    data_type: blueprint_editor::PinType::Object,
                }],
            });
        let bytes = blueprint_editor::encode_program(&document).unwrap();
        let fingerprint = db::BlobId::for_bytes(&bytes);
        let input = FrozenRunInput {
            project,
            project_revision: cell_project::ProjectRevision::new(1),
            root: key,
            policy: crate::input::RunReadPolicy::ConfirmedAuthor,
            assets: BTreeMap::from([(
                key,
                FrozenRunAsset {
                    key,
                    path,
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
        validate_public_interface_budget(&input, &[]).unwrap();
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
