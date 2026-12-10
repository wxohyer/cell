//! Release DTOs to the sole shared Player. No author decoding or compilation.
use crate::package::{LoadedDomain, LoadedPackage, asset_kind as kind};
use cell_blueprint_function::{
    CallableIdentity, ExactCallableRef, ImplementationRef, LibraryCatalogEntry,
};
use cell_player::functions::*;
use cell_player::prepared::*;
use cell_release::{RangeSource, ResourceKey};
use cell_resources::{RuntimeAssetKey, RuntimeEntryKind, scene_release::SceneReleaseAsset};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
#[derive(Clone, Copy, Default)]
pub struct ExecutionPolicy {
    pub allow_external_functions: bool,
}
struct SceneCpuPreparation {
    scenes: BTreeMap<RuntimeAssetKey, Arc<PreparedSceneRuntimeInput>>,
    // Keep accounting after its source/cache owners. It supplies no execution authority.
    source_budget: Arc<cell_resources::scene_budget::SceneSourceBudget>,
}

/// A single, consuming handoff from the existing CPU worker to local installation.
/// Fields are private and the type is not Clone; only the checked package creates it.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct CpuPreparedPackage<S> {
    package: LoadedPackage<S>,
    scene: SceneCpuPreparation,
    context: cell_storage::OperationContext,
    // Last: even rejected candidates release their actual source data before admission.
    admission_keepalive: Arc<dyn Send + Sync>,
}
#[cfg(not(target_arch = "wasm32"))]
impl<S: RangeSource> CpuPreparedPackage<S> {
    pub(crate) fn summary(&self) -> (db::BlobId, usize) {
        (
            self.package.manifest.content_id,
            self.package.resources.len(),
        )
    }
    pub(crate) fn context(&self) -> &cell_storage::OperationContext {
        &self.context
    }
    /// Only the host launch path calls this with its registry and current local policy.
    pub(crate) async fn finish(
        self,
        registry: &eui::WidgetFactoryRegistry,
        policy: ExecutionPolicy,
    ) -> Result<Arc<PreparedPlayerInput>, String> {
        self.context.check(0).map_err(|e| e.to_string())?;
        let Self {
            package,
            scene,
            context,
            admission_keepalive,
        } = self;
        let result = package
            .finish_player_with_scenes(scene, registry, policy, &context)
            .await;
        drop(package);
        drop(admission_keepalive);
        result
    }
}

fn asset_key(key: &ResourceKey) -> RuntimeAssetKey {
    RuntimeAssetKey {
        asset: key.asset,
        pinned: Some(key.revision),
    }
}
fn digest(text: &str) -> Result<db::BlobId, String> {
    text.strip_prefix("sha256:")
        .ok_or_else(|| "无效函数摘要".to_string())
        .and_then(|hex| format!("blob:{hex}").parse().map_err(|e| format!("{e}")))
}
impl<S: RangeSource> LoadedPackage<S> {
    fn validate_preparation_sources(
        &self,
        context: &cell_storage::OperationContext,
    ) -> Result<(), String> {
        context.check(0).map_err(|e| e.to_string())?;
        crate::package::validate_project_identity(&self.manifest)?;
        for (key, resource) in &self.resources {
            if key != &resource.record.key || key.source_project != self.manifest.application.id {
                return Err("准备输入的完整资源身份不一致".into());
            }
        }
        Ok(())
    }

    /// No registry, execution installation, helper, Widget, device or Run enters this candidate.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) async fn into_cpu_candidate(
        self,
        context: cell_storage::OperationContext,
    ) -> Result<CpuPreparedPackage<S>, String> {
        let scene = self.prepare_scene_cpu(&context).await?;
        let admission_keepalive: Arc<dyn Send + Sync> = self.admission.clone();
        context.check(0).map_err(|e| e.to_string())?;
        Ok(CpuPreparedPackage {
            package: self,
            scene,
            context,
            admission_keepalive,
        })
    }

    async fn prepare_scene_cpu(
        &self,
        context: &cell_storage::OperationContext,
    ) -> Result<SceneCpuPreparation, String> {
        #[cfg(not(target_arch = "wasm32"))]
        let metrics_started = log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
            .then(std::time::Instant::now);
        self.validate_preparation_sources(context)?;
        let mut scene_sources = Vec::new();
        for (key, resource) in &self.resources {
            context.check(0).map_err(|e| e.to_string())?;
            scene_sources.push(SceneReleaseAsset {
                source: cell_resources::read_port::ResourceSourceKey {
                    project: key.source_project,
                    asset: key.asset,
                    revision: key.revision,
                },
                kind: kind(&resource.record.kind),
                format: match &resource.domain {
                    LoadedDomain::RawSource(data) => data
                        .format
                        .strip_prefix("media.gaussian.")
                        .map(str::to_owned),
                    _ => None,
                },
                descriptor: resource
                    .raw_source
                    .as_ref()
                    .unwrap_or(&resource.descriptor)
                    .clone(),
                blocks: if resource.raw_source.is_some() {
                    BTreeMap::new()
                } else {
                    resource.payloads.clone()
                },
            });
        }
        let mut scenes = BTreeMap::new();
        let scene_cache = Arc::new(cell_resources::resource_cache::ResourceCache::new(
            Default::default(),
        ));
        let mut scene_budget = cell_resources::scene_budget::SceneSourceBudget::default();
        for (key, resource) in &self.resources {
            context.check(0).map_err(|e| e.to_string())?;
            if !matches!(
                resource.domain,
                LoadedDomain::Scene(_) | LoadedDomain::Prefab(_)
            ) {
                continue;
            }
            let source = scene_sources
                .iter()
                .find(|source| {
                    source.source.asset == key.asset
                        && source.source.revision == key.revision
                        && source.source.project == key.source_project
                })
                .ok_or("场景来源缺失")?;
            let snapshot = cell_resources::scene_release::prepare_release_scene_with_cache(
                source,
                &scene_sources,
                self.manifest.content_id,
                context,
                scene_cache.clone(),
            )
            .await
            .map_err(|e| e.to_string())?;
            let snapshot = Arc::new(snapshot);
            scene_budget.source(&snapshot).map_err(|e| e.to_string())?;
            scene_budget
                .cache(&scene_cache)
                .map_err(|e| e.to_string())?;
            let versions = scene_sources
                .iter()
                .filter(|s| s.source.project == key.source_project)
                .map(|s| {
                    (
                        cell_3d::projection::ResourceVersion {
                            asset: s.source.asset,
                            revision: s.source.revision,
                        },
                        RuntimeAssetKey {
                            asset: s.source.asset,
                            pinned: Some(s.source.revision),
                        },
                    )
                })
                .collect();
            let runtime_key = asset_key(key);
            if scenes
                .insert(
                    runtime_key,
                    Arc::new(PreparedSceneRuntimeInput {
                        key: runtime_key,
                        source: snapshot,
                        versions,
                    }),
                )
                .is_some()
            {
                return Err("准备场景身份重复".into());
            }
        }
        context.check(0).map_err(|e| e.to_string())?;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(started) = metrics_started
            && log::log_enabled!(target: "cell_load_metrics", log::Level::Debug)
        {
            log::debug!(target: "cell_load_metrics",
                "event=scene_cpu_ready thread={:?} elapsed_us={} sources={} allocations={} retained_upper_bytes={} cache={:?} reader_payload_inflight_bytes={} admission_credits={} scope=run_cpu_admission_not_rss",
                std::thread::current().id(), started.elapsed().as_micros(),
                scene_budget.source_count(), scene_budget.allocation_count(), scene_budget.retained_bytes(),
                scene_cache.stats(), self.reader.payload_bytes_in_flight(), self.admission.credits());
        }
        Ok(SceneCpuPreparation {
            scenes,
            source_budget: Arc::new(scene_budget),
        })
    }

    /// Called only after an explicit host launch action. Inspection never grants execution.
    pub async fn prepare_player(
        &self,
        registry: &eui::WidgetFactoryRegistry,
        policy: ExecutionPolicy,
    ) -> Result<Arc<PreparedPlayerInput>, String> {
        self.prepare_player_with_context(
            registry,
            policy,
            &cell_storage::OperationContext::default(),
        )
        .await
    }
    /// Compatibility path over the same CPU Scene preparation and local installation
    /// finish used by the Native worker handoff. Registry/policy work stays on caller.
    /// Widget/Audio/GPU materialization starts later in ApplicationRun on the host thread.
    pub async fn prepare_player_with_context(
        &self,
        registry: &eui::WidgetFactoryRegistry,
        policy: ExecutionPolicy,
        context: &cell_storage::OperationContext,
    ) -> Result<Arc<PreparedPlayerInput>, String> {
        let scene = self.prepare_scene_cpu(context).await?;
        self.finish_player_with_scenes(scene, registry, policy, context)
            .await
    }

    async fn finish_player_with_scenes(
        &self,
        scene: SceneCpuPreparation,
        registry: &eui::WidgetFactoryRegistry,
        policy: ExecutionPolicy,
        context: &cell_storage::OperationContext,
    ) -> Result<Arc<PreparedPlayerInput>, String> {
        self.validate_preparation_sources(context)?;
        let root = asset_key(&self.manifest.application.entry_resource);
        let root_resource = self
            .resources
            .get(&self.manifest.application.entry_resource)
            .ok_or("发布入口不在闭包")?;
        let entry = match root_resource.domain {
            LoadedDomain::Blueprint(_) => RuntimeEntryKind::Blueprint,
            LoadedDomain::Ui(_) => RuntimeEntryKind::Ui,
            LoadedDomain::Scene(_) => RuntimeEntryKind::Scene,
            _ => return Err("资源不是可运行的项目入口".into()),
        };
        let mut assets = BTreeMap::new();
        let mut floating = BTreeMap::new();
        let mut ambiguous = BTreeSet::new();
        let mut programs = BTreeMap::new();
        let mut binding_plans = BTreeMap::new();
        let mut resources = Vec::new();
        let mut ui_documents = BTreeMap::new();
        let mut effects = BTreeMap::new();
        for (key, resource) in &self.resources {
            context.check(0).map_err(|e| e.to_string())?;
            let source = resource.source;
            let runtime_key = asset_key(key);
            if assets
                .insert(
                    runtime_key,
                    PlayerRunAsset {
                        key: runtime_key,
                        path: db::AssetPath::new(format!(
                            "published/{}/{}",
                            key.asset.as_raw().as_uuid().simple(),
                            key.revision.as_raw().as_uuid().simple()
                        ))
                        .map_err(|e| e.to_string())?,
                        kind: kind(&resource.record.kind),
                        fingerprint: db::BlobId::for_bytes(&resource.descriptor),
                        source,
                        logical_bytes: resource.descriptor.len(),
                    },
                )
                .is_some()
            {
                return Err("准备资产身份投影重复".into());
            }
            if let Some(old) = floating.insert(key.asset, runtime_key) {
                if old != runtime_key {
                    ambiguous.insert(key.asset);
                }
            }
            if let Some(source) = source {
                resources.push(source);
            }
            if let Some(behavior) = &resource.behavior {
                if programs
                    .insert(runtime_key, behavior.program.clone())
                    .is_some()
                    || binding_plans
                        .insert(runtime_key, behavior.plan.clone())
                        .is_some()
                {
                    return Err("准备程序或绑定身份重复".into());
                }
            }
            if let LoadedDomain::Ui(data) = &resource.domain {
                let slot = resource
                    .behavior
                    .as_ref()
                    .map(|b| b.plan.binding_owner.slot.into_raw());
                let prepared = cell_player::ui::PreparedUiDocument::from_runtime_data(
                    data,
                    0,
                    slot,
                    registry,
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
                let prepared = prepared.try_map_resources(|key| {
                    self.resources
                        .get(key)
                        .and_then(|r| r.source)
                        .ok_or_else(|| "UI运行引用没有完整发行来源".to_string())
                })?;
                if ui_documents
                    .insert(runtime_key, Arc::new(prepared))
                    .is_some()
                {
                    return Err("准备UI身份重复".into());
                }
            }
            if resource.record.kind == "cell.effect" {
                let document = cell_3d::asset::AssetDocument::decode(&resource.descriptor)
                    .map_err(|e| format!("特效运行描述损坏：{e}"))?;
                let cell_3d::asset::AssetData::Effect(effect) = document.data else {
                    return Err("特效资源内容类型不匹配".into());
                };
                if effects.insert(runtime_key, Arc::new(effect)).is_some() {
                    return Err("准备特效身份重复".into());
                }
            }
        }
        for key in ambiguous {
            floating.remove(&key);
        }
        let directory = Arc::new(PlayerResourceDirectory {
            project: self.manifest.application.id,
            root,
            assets,
            floating,
        });
        let mut constructor_overrides = BTreeMap::new();
        for ((parent, instance), values) in &self.constructor_overrides {
            if parent.source_project != self.manifest.application.id
                || !self.resources.contains_key(parent)
            {
                return Err("构造计划父来源不在本项目闭包".into());
            }
            if constructor_overrides
                .insert((asset_key(parent), *instance), values.clone())
                .is_some()
            {
                return Err("构造计划投影身份重复".into());
            }
        }
        let SceneCpuPreparation {
            scenes,
            source_budget,
        } = scene;
        let platform_target = if cfg!(target_arch = "wasm32") {
            cell_blueprint_function::LibraryTarget::Web
        } else {
            cell_blueprint_function::LibraryTarget::Native
        };
        let mut library_catalog = cell_player::functions::builtin::catalog().to_vec();
        let mut function_libraries = PreparedFunctionLibraries::default();
        let mut sync_functions = PreparedSyncLibraries::default();
        let mut execution_entries = Vec::new();
        for (key, resource) in &self.resources {
            context.check(0).map_err(|e| e.to_string())?;
            let LoadedDomain::FunctionPackage(package) = &resource.domain else {
                continue;
            };
            let source = blueprint_definition::LibraryPackageSource {
                project: key.source_project.into_raw(),
                asset: key.asset.into_raw(),
                revision: key.revision.into_raw(),
            };
            let library = Arc::new(package.library().clone());
            for module in package.modules().values() {
                context.check(0).map_err(|e| e.to_string())?;
                for entry in &module.section().entries {
                    let reference = ExactCallableRef {
                        identity: CallableIdentity {
                            library: package.library().identity(),
                            function_id: entry.function_id.clone(),
                            contract_version: entry.contract_version.clone(),
                            contract_digest: entry.contract_digest.clone(),
                        },
                        implementation: ImplementationRef::Wasm {
                            package_digest: package.digest().into(),
                            module_digest: module.digest().into(),
                            entry_key: entry.entry_key,
                            abi_version: module.section().abi_version,
                            profile: module.section().profile.clone(),
                        },
                    };
                    let catalog = LibraryCatalogEntry {
                        library: library.clone(),
                        reference,
                        package_source: Some(source),
                    };
                    catalog.validate()?;
                    library_catalog.push(catalog.clone());
                    let executed = programs.values().any(|program| {
                        program.required_library_calls.iter().any(|call| {
                            call.package_source() == Some(source)
                                && call.reference() == &catalog.reference
                        })
                    });
                    if executed {
                        if !cell_player::application_runtime_host::supports_function_release_profile(
                            platform_target,
                            &module.section().profile,
                        ) {
                            return Err("发行宿主不支持精确外部函数profile".into());
                        }
                        execution_entries.push((
                            package.clone(),
                            Arc::new(module.clone()),
                            catalog,
                        ));
                    }
                }
            }
        }
        let mut actual_functions = BTreeSet::new();
        for program in programs.values() {
            for call in &program.required_library_calls {
                let reference = call.reference();
                let (implementation_sha256, profile) = match &reference.implementation {
                    ImplementationRef::Builtin { targets, .. } => {
                        if !targets.contains(&platform_target) {
                            return Err("内置函数不支持Native目标".into());
                        }
                        cell_player::functions::builtin::authorize(&library_catalog, call)
                            .map_err(|e| e.to_string())?;
                        (
                            db::BlobId::for_bytes(
                                &blueprint_program_codec::encode_function_implementation(
                                    &reference.implementation,
                                    Default::default(),
                                )?,
                            ),
                            "builtin".to_owned(),
                        )
                    }
                    ImplementationRef::Wasm {
                        module_digest,
                        profile,
                        ..
                    } => {
                        if !execution_entries.iter().any(|(_, _, entry)| {
                            entry.package_source == call.package_source()
                                && &entry.reference == reference
                        }) {
                            return Err("程序的精确外部函数实现在发布闭包缺失".into());
                        }
                        (digest(module_digest)?, profile.clone())
                    }
                };
                actual_functions.insert(cell_release::ExactFunctionImplementation {
                    library: format!(
                        "{}/{}",
                        reference.identity.library.namespace, reference.identity.library.id
                    ),
                    function_id: reference.identity.function_id.clone(),
                    version: reference.identity.library.version.clone(),
                    contract_sha256: digest(&reference.identity.contract_digest)?,
                    implementation_sha256,
                    profile,
                });
            }
        }
        if actual_functions
            != self
                .manifest
                .runtime_contract
                .exact_function_implementations
                .iter()
                .cloned()
                .collect()
        {
            return Err("Manifest函数实施集合与实际程序不同".into());
        }
        // First pass above validates the full frozen metadata and exact
        // manifest contracts. Only actual invoked entries receive installation
        // authority; a type-only or other-platform module is metadata only.
        if !execution_entries.is_empty() && !policy.allow_external_functions {
            return Err("发行宿主策略未授权外部函数执行".into());
        }
        let published_content_id = *self.manifest.content_id.as_bytes();
        let allowed = execution_entries
            .iter()
            .map(|(_, _, entry)| entry.clone())
            .collect::<Vec<_>>();
        let installation = FunctionInstallationLease::new(published_content_id, &allowed)?;
        for (package, module, catalog) in execution_entries {
            context.check(0).map_err(|e| e.to_string())?;
            let grant = FunctionExecutionGrant::approved_for_installation(&installation, &catalog)?;
            if cell_blueprint_function_wasm::section::is_sync_number_profile(
                &module.section().profile,
            ) {
                sync_functions.push(&package, catalog, grant).await?;
            } else {
                function_libraries
                    .implementations
                    .push(PreparedFunctionImplementation {
                        entry: catalog,
                        module,
                        grant,
                    });
            }
        }
        let mut prepared = PreparedPlayerInput {
            published_content_id: Some(published_content_id),
            installation: Some(installation),
            resource_retention: vec![self.admission.clone(), source_budget],
            library_catalog: Arc::new(library_catalog),
            function_libraries: Arc::new(function_libraries),
            sync_functions: Arc::new(sync_functions),
            frozen: directory,
            entry,
            entry_policy: RuntimeEntryPolicy::ProjectMain,
            programs,
            binding_plans,
            resources,
            library_types: vec![],
            scenes,
            effects,
            ui_documents,
            constructor_overrides,
            #[cfg(all(unix, not(target_arch = "wasm32")))]
            native_helper: None,
        };
        prepared.library_types = cell_player::frozen_library_types::candidates(&prepared)?;
        context.check(0).map_err(|e| e.to_string())?;
        Ok(Arc::new(prepared))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "prepare/cpu_candidate_tests.rs"]
mod cpu_candidate_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "prepare/plot_lesson_tests.rs"]
mod plot_lesson_tests;
