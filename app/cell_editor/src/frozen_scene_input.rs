//! Read-only bridge from an authorized frozen closure to the existing Scene
//! preparation pipeline. Private projection versions never enter Project IO.
use crate::run_input::{FrozenAssetKey, FrozenRunInput};
use cell_3d::projection::ResourceVersion;
#[cfg(test)]
use cell_project::ProjectSessionErrorCode as Code;
use cell_project::ProjectSessionQueryPort;
use cell_storage::OperationContext;
#[cfg(test)]
use db::{AssetId, AssetRevisionId, BlobId, ProjectId};
#[cfg(test)]
use scene_editor::{SceneSnapshotReadPort, SceneSourceProvenance};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone)]
pub struct PreparedSceneRuntimeInput {
    pub key: FrozenAssetKey,
    pub source: Arc<scene_editor::SceneResourceSnapshot>,
    pub versions: BTreeMap<ResourceVersion, FrozenAssetKey>,
}

pub use crate::frozen_resource_input::FrozenResourceReader as FrozenSceneReader;

pub async fn prepare_scene(
    input: &FrozenRunInput,
    session: &dyn ProjectSessionQueryPort,
    key: FrozenAssetKey,
    context: OperationContext,
) -> Result<PreparedSceneRuntimeInput, String> {
    prepare_scene_with_cache(input, session, key, context, None).await
}
pub async fn prepare_scene_with_cache(
    input: &FrozenRunInput,
    session: &dyn ProjectSessionQueryPort,
    key: FrozenAssetKey,
    context: OperationContext,
    cache: Option<Arc<editor_resources::resource_cache::ResourceCache>>,
) -> Result<PreparedSceneRuntimeInput, String> {
    prepare_scene_with_demand(
        input,
        session,
        key,
        context,
        cache,
        cell_3d::display::ResourceDemand::FULL,
    )
    .await
}

pub(crate) async fn prepare_scene_with_demand(
    input: &FrozenRunInput,
    session: &dyn ProjectSessionQueryPort,
    key: FrozenAssetKey,
    context: OperationContext,
    cache: Option<Arc<editor_resources::resource_cache::ResourceCache>>,
    demand: cell_3d::display::ResourceDemand,
) -> Result<PreparedSceneRuntimeInput, String> {
    let reader = FrozenSceneReader::new(input, session, key)
        .map_err(|e| format!("[catalog] confirmed_payload_bytes=0: {e}"))?;
    let waiting_reader = crate::project_controller::RetryingSceneReadPort::await_busy(&reader);
    let mut plan = scene_editor::SceneLoadPlan::describe_with_reader(
        &waiting_reader,
        key.asset,
        scene_editor::SceneSnapshotRequest {
            project: input.project,
            revision: input.project_revision,
            limits: Default::default(),
            context: context.clone(),
        },
        demand,
        cache,
    )
    .await
    .map_err(|e| e.to_string())?;
    while !plan.is_complete() {
        context.check(0).map_err(|e| {
            format!(
                "[step] confirmed_payload_bytes={}: {e}",
                plan.snapshot().stats.resource_bytes_read,
            )
        })?;
        let progress = crate::project_controller::step_scene_plan_while_busy(
            &mut plan,
            &waiting_reader,
            Default::default(),
            None,
        )
        .await
        .map_err(|e| e.to_string())?;
        if let Some(required) = progress.minimum_required_payload_bytes {
            if required > input.payload_bytes_limit {
                return Err("场景单份载荷超出冻结预算".into());
            }
            crate::project_controller::step_scene_plan_while_busy(
                &mut plan,
                &waiting_reader,
                scene_editor::SceneLoadStepBudget {
                    max_payload_bytes: required,
                    max_objects: 1,
                },
                None,
            )
            .await
            .map_err(|e| e.to_string())?;
        }
    }
    let mut source = plan.into_complete_snapshot().map_err(|e| e.to_string())?;
    if source.provenance.is_none() {
        return Err("运行场景缺少冻结来源证明".into());
    }
    // UI payloads are prepared in the Player's UI directory, not by the mesh
    // loader. Preserve their exact frozen floating selection on the Scene too.
    for (version, key) in &reader.versions {
        if input.floating.get(&key.asset) == Some(key)
            && input
                .assets
                .get(key)
                .is_some_and(|asset| asset.kind == cell_3d::ui_surface::ui_asset_kind())
        {
            source.current_versions.insert(version.asset, *version);
        }
    }
    Ok(PreparedSceneRuntimeInput {
        key,
        source: Arc::new(source),
        versions: reader.versions,
    })
}
