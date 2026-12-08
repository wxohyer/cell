//! 场景编辑基线校验、层级引用解析与错误构造辅助实现。

use super::*;

pub(super) fn check_scene_baseline(
    port: &dyn ProjectSessionQueryPort,
    target: SceneEditTarget,
    mode: ScenePreparationMode,
) -> Result<(), Error> {
    check_target(port, target)?;
    if let ScenePreparationMode::Accepted(expected) = mode {
        match port.author_cursor()? {
            Some(current) if current == expected => {}
            Some(_) => {
                return Err(error(
                    Code::RevisionConflict,
                    "Scene Accepted Root changed while planning",
                ));
            }
            None => {
                return Err(error(
                    Code::Unsupported,
                    "provider cannot prove the Scene Accepted Root cursor",
                ));
            }
        }
    }
    Ok(())
}

pub(super) async fn finish_scene_command(
    mode: ScenePreparationMode,
    port: &dyn ProjectSessionPort,
    target: SceneEditTarget,
    command: ProjectCommand,
    label: &str,
    context: &OperationContext,
    read_bytes: u64,
) -> Result<ScenePlan, Error> {
    check_context(context, read_bytes)?;
    check_scene_baseline(port, target, mode)?;
    match mode {
        ScenePreparationMode::Published => {
            prepare_command(port, target, command, label, context, read_bytes)
                .await
                .map(ScenePlan::Published)
        }
        ScenePreparationMode::Accepted(_) => {
            if !matches!(&command, ProjectCommand::ApplySemanticAction { .. }) {
                return Err(error(
                    Code::Unsupported,
                    "Scene session planner cannot return a publication or resource transaction",
                ));
            }
            Ok(ScenePlan::Accepted(command))
        }
    }
}

pub(super) async fn prepare_command(
    port: &dyn ProjectSessionPort,
    target: SceneEditTarget,
    command: ProjectCommand,
    label: &str,
    context: &OperationContext,
    read_bytes: u64,
) -> Result<ProjectPreparedCommand, Error> {
    check_context(context, read_bytes)?;
    check_target(port, target)?;
    let prepared = port
        .prepare_command(command, label.to_owned(), target.expected_project_revision)
        .await?;
    check_context(context, read_bytes)?;
    Ok(prepared)
}

/// Recover only the exact animation family retained by the import baseline for this Prefab's
/// single Model. Names and paths are deliberately ignored. Edited clips cannot silently inherit
/// the baseline because current Animator references still float by AssetId.
pub(super) async fn imported_animation_clips(
    mode: ScenePreparationMode,
    port: &dyn ProjectSessionQueryPort,
    target: SceneEditTarget,
    prefab: &PrefabDocument,
    context: &OperationContext,
    read_bytes: &mut u64,
) -> Result<Vec<AssetId>, Error> {
    if prefab
        .scene
        .components
        .values()
        .any(|component| matches!(component.kind, SceneComponentKind::Animator { .. }))
    {
        // New imports author their exact Animator inside the Prefab definition. The fallback
        // below exists only for v1 Prefabs and must not create a second driver.
        return Ok(Vec::new());
    }
    let models: BTreeSet<_> = prefab
        .scene
        .components
        .values()
        .filter_map(|component| match component.kind {
            SceneComponentKind::MeshRenderer { model, .. }
            | SceneComponentKind::SkinnedMeshRenderer { model, .. } => Some(model),
            _ => None,
        })
        .collect();
    if models.len() != 1 {
        // A general Prefab may be empty or contain several render resources. Without one exact
        // imported Model there is no safe animation association to infer.
        return Ok(Vec::new());
    }
    let model = *models.iter().next().unwrap();
    let catalog = port.current_catalog()?;
    if catalog.project_id != target.project {
        return Err(error(
            Code::InvalidTarget,
            "animation catalog belongs to another project",
        ));
    }
    let model_revision = catalog
        .assets
        .get(&model)
        .filter(|asset| asset.kind == db::AssetKind::Model)
        .and_then(|asset| asset.current_revision)
        .ok_or_else(|| error(Code::InvalidTarget, "Prefab Model has no current revision"))?;
    let records: BTreeSet<_> = catalog
        .dependencies
        .iter()
        .filter(|edge| edge.target == model && edge.pinned_revision == Some(model_revision))
        .filter_map(|edge| {
            catalog
                .assets
                .get(&edge.source)
                .is_some_and(|asset| asset.kind == db::AssetKind::Custom(IMPORT_RECORD_KIND.into()))
                .then_some(edge.source)
        })
        .collect();
    let record = match records.len() {
        0 => return Ok(Vec::new()),
        1 => *records.iter().next().unwrap(),
        _ => {
            return Err(error(
                Code::InvalidTarget,
                "Prefab Model has multiple exact import baselines",
            ));
        }
    };
    let author = read_author_for_mode(
        mode,
        port,
        target,
        record,
        "cell.import_record",
        context,
        read_bytes,
    )
    .await?;
    let record = ImportRecord::decode(&author.document.bytes).map_err(|failure| {
        error(
            Code::InvalidRequest,
            format!("invalid import baseline: {failure}"),
        )
    })?;
    let model_targets: Vec<_> = record
        .source_map
        .mappings
        .iter()
        .filter(|mapping| mapping.target.asset == model)
        .collect();
    if model_targets.is_empty()
        || model_targets
            .iter()
            .any(|mapping| mapping.target.baseline_revision != Some(model_revision))
    {
        return Err(error(
            Code::InvalidTarget,
            "import baseline does not exactly identify the Prefab Model revision",
        ));
    }
    let mut clips = BTreeSet::new();
    for mapping in &record.source_map.mappings {
        let Some(asset) = catalog.assets.get(&mapping.target.asset) else {
            continue;
        };
        if asset.kind != db::AssetKind::Animation {
            continue;
        }
        let baseline = mapping.target.baseline_revision.ok_or_else(|| {
            error(
                Code::InvalidTarget,
                "imported Animation baseline revision is absent",
            )
        })?;
        if asset.current_revision != Some(baseline) {
            return Err(error(
                Code::RevisionConflict,
                "imported Animation changed after the retained baseline",
            ));
        }
        if catalog
            .revisions
            .get(&baseline)
            .is_none_or(|revision| revision.asset_id != asset.id)
        {
            return Err(error(
                Code::InvalidTarget,
                "imported Animation baseline has the wrong owner",
            ));
        }
        clips.insert(asset.id);
    }
    Ok(clips.into_iter().collect())
}

pub(super) async fn read_author_for_mode(
    mode: ScenePreparationMode,
    port: &dyn ProjectSessionQueryPort,
    target: SceneEditTarget,
    asset: AssetId,
    domain: &str,
    context: &OperationContext,
    read_bytes: &mut u64,
) -> Result<ProjectAuthorDocument, Error> {
    check_scene_baseline(port, target, mode)?;
    check_context(context, *read_bytes)?;
    let max_bytes = context.byte_budget.map_or(MAX_AUTHOR_BYTES, |budget| {
        MAX_AUTHOR_BYTES.min(budget.saturating_sub(*read_bytes))
    });
    let author = port
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: target.project,
                asset,
                expected_project_revision: target.expected_project_revision,
                max_bytes,
            },
            context.clone(),
        )
        .await?;
    check_scene_baseline(port, target, mode)?;
    if author.project != target.project || author.asset != asset || author.document.domain != domain
    {
        return Err(error(
            Code::InvalidTarget,
            "author identity or domain does not match the requested document",
        ));
    }
    if author.project_revision != target.expected_project_revision {
        return Err(error(
            Code::RevisionConflict,
            "author project revision changed",
        ));
    }
    let bytes = author.document.bytes.len() as u64;
    if bytes > max_bytes {
        return Err(error(
            Code::BudgetExceeded,
            "Scene edit author input exceeds its byte budget",
        ));
    }
    *read_bytes = read_bytes.checked_add(bytes).ok_or_else(|| {
        error(
            Code::BudgetExceeded,
            "Scene edit author byte count overflow",
        )
    })?;
    check_context(context, *read_bytes)?;
    Ok(author)
}

pub(super) fn check_target(port: &dyn ProjectSessionQueryPort, target: SceneEditTarget) -> Result<(), Error> {
    if port.manifest().project_id != target.project {
        return Err(error(
            Code::InvalidTarget,
            "Scene edit belongs to another project",
        ));
    }
    let current = port.current_explorer_snapshot()?;
    if current.project_id != target.project {
        return Err(error(
            Code::InvalidTarget,
            "project snapshot identity changed",
        ));
    }
    if current.generation != target.expected_project_revision.value() {
        return Err(error(
            Code::RevisionConflict,
            "Scene edit project revision is stale",
        ));
    }
    Ok(())
}

pub(super) fn parent_reference(
    asset: AssetId,
    scene: &SceneDocument,
    parent: Option<SceneEntityId>,
) -> Result<SemanticRef, Error> {
    match parent {
        Some(entity) => {
            require_entity(scene, entity)?;
            Ok(entity_ref(asset, entity))
        }
        None => Ok(scene_root_ref(asset)),
    }
}

pub(super) fn require_entity(scene: &SceneDocument, entity: SceneEntityId) -> Result<(), Error> {
    if scene.entities.contains_key(&entity) {
        Ok(())
    } else {
        Err(error(Code::InvalidRequest, "Scene entity does not exist"))
    }
}

pub(super) fn hierarchy_index(index: usize) -> Result<SemanticValue, Error> {
    i64::try_from(index)
        .map(SemanticValue::Integer)
        .map_err(|_| {
            error(
                Code::InvalidRequest,
                "Scene hierarchy index exceeds the semantic integer range",
            )
        })
}

pub(super) fn transform_arguments(transform: SceneTransform) -> BTreeMap<SemanticName, SemanticValue> {
    [
        ("scene.translation_x", transform.translation[0]),
        ("scene.translation_y", transform.translation[1]),
        ("scene.translation_z", transform.translation[2]),
        ("scene.rotation_x", transform.rotation[0]),
        ("scene.rotation_y", transform.rotation[1]),
        ("scene.rotation_z", transform.rotation[2]),
        ("scene.rotation_w", transform.rotation[3]),
        ("scene.scale_x", transform.scale[0]),
        ("scene.scale_y", transform.scale[1]),
        ("scene.scale_z", transform.scale[2]),
    ]
    .into_iter()
    .map(|(key, value)| (semantic_name(key), SemanticValue::Number(value)))
    .collect()
}

pub(super) fn semantic_name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("built-in Scene semantic name")
}

pub(super) fn error(code: Code, message: impl Into<String>) -> Error {
    Error::new(code, OPERATION, message)
}

pub(super) fn adapter_error(error: ProjectCommandError) -> Error {
    Error::from_command(OPERATION, error.code, error.message)
}

pub(super) fn check_context(context: &OperationContext, bytes: u64) -> Result<(), Error> {
    context.check(bytes).map_err(|failure| match failure {
        StorageError::Cancelled => error(Code::Cancelled, failure.to_string()),
        _ => error(Code::BudgetExceeded, failure.to_string()),
    })
}
