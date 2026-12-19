//! Author-side frozen proof checks and domain preparation for the shared Player.
use crate::{run_compile::PreparedRunInput, run_input::FrozenRunAsset};
use blueprint::*;
use cell_player::prepared::*;
use std::{collections::BTreeMap, sync::Arc};

pub fn prepare_metadata(input: &Arc<PreparedRunInput>) -> Result<PreparedPlayerInput, String> {
    let mut assets = BTreeMap::new();
    for (key, asset) in &input.frozen.assets {
        let source =
            match crate::run_compile::frozen_reference(&input.frozen, key.asset, key.pinned) {
                Ok(source) => Some(source),
                Err(_) if asset.kind == blueprint_editor::function_package_kind() => {
                    let revision = key.pinned.ok_or("函数包必须固定确切保存版本")?;
                    if asset.saved_revision != Some(revision) || asset.dirty {
                        return Err("函数包完整保存身份不匹配".into());
                    }
                    None
                }
                Err(error) if error == "该资源没有运行引用类型" => None,
                Err(error) => return Err(error),
            };
        assets.insert(
            *key,
            PlayerRunAsset {
                key: *key,
                path: asset.path.clone(),
                kind: asset.kind.clone(),
                fingerprint: asset.fingerprint,
                source,
                logical_bytes: asset.bytes.len(),
                audio: (asset.kind == db::AssetKind::Audio)
                    .then(|| EncodedAudio::Frozen(asset.bytes.clone())),
            },
        );
    }
    Ok(PreparedPlayerInput {
        published_content_id: None,
        installation: None,
        frozen: Arc::new(PlayerResourceDirectory {
            project: input.frozen.project,
            root: input.frozen.root,
            assets,
            floating: input.frozen.floating.clone(),
        }),
        entry: input.entry,
        entry_policy: if input.entry == crate::run_compile::RunEntryKind::Prefab
            && input.trial_graph.is_some()
        {
            RuntimeEntryPolicy::StandalonePrefab
        } else if input.entry == crate::run_compile::RunEntryKind::Effect
            && input.trial_graph.is_some()
        {
            RuntimeEntryPolicy::StandaloneEffect
        } else {
            RuntimeEntryPolicy::ProjectMain
        },
        library_catalog: input.library_catalog.clone(),
        function_libraries: input.function_libraries.clone(),
        sync_functions: input.sync_functions.clone(),
        programs: input.programs.clone(),
        binding_plans: input.binding_plans.clone(),
        resources: input.resources.clone(),
        library_types: crate::frozen_library_types::candidates(input)?,
        scenes: BTreeMap::new(),
        effects: BTreeMap::new(),
        ui_documents: BTreeMap::new(),
        constructor_overrides: BTreeMap::new(),
        resource_retention: Vec::new(),
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        native_helper: Some(Arc::new(crate::player_function_helper::plan)),
    })
}

pub fn prepare(
    input: &Arc<PreparedRunInput>,
    registry: &eui::WidgetFactoryRegistry,
) -> Result<Arc<PreparedPlayerInput>, String> {
    let mut runtime = prepare_metadata(input)?;
    for (key, asset) in &input.frozen.assets {
        if !matches!(&asset.kind, db::AssetKind::Custom(name) if name == "ui") {
            continue;
        }
        let author = ui_editor::UiProjectAdapter::new()
            .decode_layout(&asset.bytes)
            .map_err(|e| e.to_string())?;
        let behavior = author
            .attachment
            .as_ref()
            .map(|attachment| {
                let code = match &attachment.source {
                    blueprint_editor::BehaviorSource::Inline { .. } => {
                        crate::run_compile::frozen_reference(&input.frozen, key.asset, key.pinned)
                    }
                    blueprint_editor::BehaviorSource::Shared { resource, .. } => {
                        crate::run_compile::frozen_reference(
                            &input.frozen,
                            resource.asset,
                            resource.pinned_revision,
                        )
                    }
                }?;
                Ok::<_, String>((attachment.slot_id, attachment.definition_id(), code))
            })
            .transpose()?;
        validate_behavior_link(input, *key, behavior)?;
        let document = ui_editor_frontend::prepared_scene::PreparedUiDocument::from_layout(
            &author,
            asset.author_revision.unwrap_or(0),
            registry,
            ui_editor::layout_document::LayoutBudget {
                max_nodes: 4096,
                ..Default::default()
            },
        )
        .map_err(|error| error.to_string())?;
        let document = document.try_map_resources(
            |reference: &cell_project::ProjectDomainAssetReference| {
                crate::run_compile::frozen_reference(
                    &input.frozen,
                    reference.asset,
                    reference.pinned_revision,
                )
            },
        )?;
        // The prepared root already aggregates mounts from caller-owned parts.
        let all_mounts = &document.resource_mounts;
        for mount in all_mounts {
            let target = runtime
                .frozen
                .assets
                .iter()
                .find(|(_, asset)| asset.source == Some(mount.resource))
                .map(|(key, _)| *key)
                .ok_or("UI子资源不在精确运行闭包")?;
            let values = constructor_overrides(input, target, &mount.properties)?;
            if runtime
                .constructor_overrides
                .insert((*key, mount.instance), values)
                .is_some()
            {
                return Err("UI静态子实例构造参数身份重复".into());
            }
        }
        runtime.ui_documents.insert(*key, Arc::new(document));
    }
    for (key, asset) in &input.frozen.assets {
        if !matches!(&asset.kind, db::AssetKind::Effect)
            && !matches!(&asset.kind, db::AssetKind::Custom(name) if name == "cell.effect")
        {
            continue;
        }
        let document = scene_editor::EffectAdapter::new()
            .decode(&asset.bytes)
            .map_err(|e| e.to_string())?;
        let cell_3d::asset::AssetData::Effect(effect) = document.data else {
            return Err("期望 cell.effect 描述文档".into());
        };
        let behavior = effect
            .attachment
            .as_ref()
            .map(|attachment| {
                let code = match &attachment.source {
                    blueprint_editor::BehaviorSource::Inline { .. } => {
                        crate::run_compile::frozen_reference(&input.frozen, key.asset, key.pinned)
                    }
                    blueprint_editor::BehaviorSource::Shared { resource, .. } => {
                        crate::run_compile::frozen_reference(
                            &input.frozen,
                            resource.asset,
                            resource.revision,
                        )
                    }
                }?;
                Ok::<_, String>((attachment.slot_id, attachment.definition_id(), code))
            })
            .transpose()?;
        validate_behavior_link(input, *key, behavior)?;
        let mut runtime_effect = effect;
        runtime_effect.attachment = None;
        runtime.effects.insert(*key, Arc::new(runtime_effect));
    }
    for (key, prepared) in &input.scenes {
        validate_author_scene(input, prepared)?;
        let source = prepared
            .source
            .freeze_runtime_source()
            .map_err(|e| e.to_string())?;
        runtime.scenes.insert(
            *key,
            Arc::new(PreparedSceneRuntimeInput {
                key: *key,
                source,
                versions: prepared.versions.clone(),
            }),
        );
    }
    Ok(Arc::new(runtime))
}

pub(crate) fn prepare_scene(
    input: &PreparedRunInput,
    prepared: crate::frozen_scene_input::PreparedSceneRuntimeInput,
) -> Result<PreparedSceneRuntimeInput, String> {
    validate_author_scene(input, &prepared)?;
    let source = prepared
        .source
        .freeze_runtime_source()
        .map_err(|e| e.to_string())?;
    Ok(PreparedSceneRuntimeInput {
        key: prepared.key,
        source,
        versions: prepared.versions,
    })
}

fn validate_author_scene(
    input: &PreparedRunInput,
    prepared: &crate::frozen_scene_input::PreparedSceneRuntimeInput,
) -> Result<(), String> {
    let asset = input
        .frozen
        .assets
        .get(&prepared.key)
        .ok_or("场景运行资源不在冻结闭包")?;
    if prepared.source.project != input.frozen.project
        || prepared.source.project_revision != input.frozen.project_revision
        || prepared.source.scene_asset != prepared.key.asset
        || asset
            .author_revision
            .is_some_and(|revision| revision != prepared.source.author_revision)
        || !prepared
            .source
            .demand
            .covers(cell_3d::display::ResourceDemand::FULL)
    {
        return Err("场景完整冻结来源不匹配".into());
    }
    let provenance = prepared
        .source
        .provenance
        .as_ref()
        .ok_or("运行场景缺少冻结来源证明")?;
    if !matches_provenance(
        &provenance.author,
        asset,
        input.frozen.project_revision,
        input.frozen.author_cursor,
    ) || provenance.resources.iter().any(|(version, origin)| {
        prepared
            .versions
            .get(version)
            .and_then(|key| input.frozen.assets.get(key))
            .is_none_or(|asset| {
                !matches_provenance(
                    origin,
                    asset,
                    input.frozen.project_revision,
                    input.frozen.author_cursor,
                )
            })
    }) {
        return Err("运行场景来源证明不匹配".into());
    }
    if prepared
        .source
        .blocks
        .iter()
        .any(|(hash, bytes)| db::BlobId::for_bytes(bytes) != *hash)
    {
        return Err("运行场景载荷摘要不匹配".into());
    }
    let (document, domain) = match asset.kind {
        db::AssetKind::Scene => (
            scene_editor::SceneProjectAdapter::new()
                .decode(&asset.bytes)
                .map_err(|e| e.to_string())?,
            "cell.scene",
        ),
        db::AssetKind::Prefab => (
            scene_editor::PrefabProjectAdapter::new()
                .decode(&asset.bytes)
                .map_err(|e| e.to_string())?
                .scene,
            "cell.prefab",
        ),
        _ => return Err("场景运行来源类型不匹配".into()),
    };
    let behavior = document
        .attachment
        .as_ref()
        .map(|attachment| {
            let code = match &attachment.source {
                blueprint_editor::BehaviorSource::Inline { .. } => {
                    crate::run_compile::frozen_reference(
                        &input.frozen,
                        prepared.key.asset,
                        prepared.key.pinned,
                    )
                }
                blueprint_editor::BehaviorSource::Shared { resource, .. } => {
                    crate::run_compile::frozen_reference(
                        &input.frozen,
                        resource.asset,
                        resource.revision,
                    )
                }
            }?;
            Ok::<_, String>((attachment.slot_id, attachment.definition_id(), code))
        })
        .transpose()?;
    validate_behavior_link(input, prepared.key, behavior)?;
    if document != prepared.source.scene
        || provenance.root_domain != domain
        || prepared
            .versions
            .values()
            .any(|key| !input.frozen.assets.contains_key(key))
    {
        return Err("运行场景正文与冻结依赖不匹配".into());
    }
    if prepared
        .source
        .readiness
        .values()
        .any(|state| !matches!(state, scene_editor::SceneResourceReadiness::Ready))
    {
        return Err("运行场景资源未就绪".into());
    }
    Ok(())
}

fn validate_behavior_link(
    input: &PreparedRunInput,
    key: FrozenAssetKey,
    behavior: Option<(
        blueprint_editor::BehaviorSlotId,
        blueprint_editor::DefinitionId,
        FrozenResourceRef,
    )>,
) -> Result<(), String> {
    match (
        behavior,
        input.programs.get(&key),
        input.binding_plans.get(&key),
    ) {
        (None, None, None) => Ok(()),
        (Some((slot, definition, source)), Some(program), Some(plan)) => {
            let code = DefinitionSourceKey {
                resource: source,
                definition,
            };
            if plan.binding_owner.project != input.frozen.project.into_raw()
                || plan.binding_owner.asset != key.asset.into_raw()
                || plan.binding_owner.slot != slot
                || plan.definition_source != code
                || program.definition_source != Some(code)
            {
                return Err("运行行为槽位或完整代码来源与冻结作者定义不匹配".into());
            }
            Ok(())
        }
        _ => Err("运行行为链接、代码程序和实例绑定计划不完整".into()),
    }
}

pub(crate) fn constructor_overrides(
    input: &PreparedRunInput,
    key: crate::run_input::FrozenAssetKey,
    properties: &BTreeMap<
        blueprint_editor::ExportId,
        ui_editor::resource_instance::UiConstructorProperty,
    >,
) -> Result<BTreeMap<blueprint_editor::VariableId, Value>, String> {
    cell_publish::compile::constructor_overrides(input, key, properties)
}

fn matches_provenance(
    origin: &scene_editor::SceneSourceProvenance,
    asset: &FrozenRunAsset,
    project_revision: cell_project::ProjectRevision,
    cursor: Option<cell_project::ProjectEditCursor>,
) -> bool {
    match origin {
        scene_editor::SceneSourceProvenance::Author {
            project_revision: actual,
            document_revision,
            fingerprint,
            dirty,
            saved_revision,
            author_cursor,
        } => {
            asset.author_revision == Some(*document_revision)
                && *actual == project_revision
                && *fingerprint == asset.fingerprint
                && *dirty == asset.dirty
                && *saved_revision == asset.saved_revision
                && *author_cursor == cursor
        }
        scene_editor::SceneSourceProvenance::Published {
            revision,
            content_hash,
        } => {
            asset.author_revision.is_none()
                && asset.key.pinned.or(asset.saved_revision) == Some(*revision)
                && asset.fingerprint == *content_hash
        }
    }
}
