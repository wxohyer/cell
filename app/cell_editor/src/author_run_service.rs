//! Product author-to-Player preparation shared by GUI and non-Widget Hosts.
//! This composes the original freezer/compiler/domain validators; it creates no
//! Project commands, execution approvals, simulation clock or runtime authority.
use crate::{frozen_function_input::FunctionExecutionGrant, run_compile::PreparedRunInput};
use cell_project::{ProjectEditCursor, ProjectRevision, ProjectSessionPort};
use cell_storage::OperationContext;
use std::{collections::BTreeMap, sync::Arc};

pub use cell_publish::compile::TrialSelection;
pub use cell_publish::input::{RunInputLimits, RunReadPolicy};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthorRunEntry {
    Main,
    Asset(db::AssetId),
    UiTest(db::AssetId),
    GraphTrial(TrialSelection),
    InteractiveGraphTrial(TrialSelection),
}
/// The caller captures this baseline from its authorized original Session. A
/// stale baseline is rejected, never replaced with a newer cursor or Saved root.
#[derive(Clone, Debug)]
pub struct AuthorRunRequest {
    pub project: db::ProjectId,
    pub revision: ProjectRevision,
    pub author_cursor: Option<ProjectEditCursor>,
    pub policy: RunReadPolicy,
    pub entry: AuthorRunEntry,
    pub limits: RunInputLimits,
}

/// CPU/source phase. WidgetFactoryRegistry remains on the installing Host thread;
/// this result is not complete Player/UI validation until prepare_player succeeds.
pub async fn prepare_source(
    session: &dyn ProjectSessionPort,
    request: AuthorRunRequest,
    function_grants: &BTreeMap<String, FunctionExecutionGrant>,
    cache: Option<Arc<editor_resources::resource_cache::ResourceCache>>,
    context: OperationContext,
) -> Result<Arc<PreparedRunInput>, String> {
    if session.manifest().project_id != request.project {
        return Err("运行准备来源属于其他项目".into());
    }
    let cursor = crate::run_input::read_with_backoff(&context, || {
        std::future::ready(session.author_cursor())
    })
    .await
    .map_err(|error| error.to_string())?;
    if cursor != request.author_cursor {
        return Err("运行准备期间作者游标已变化，请重新读取运行来源".into());
    }
    if let AuthorRunEntry::GraphTrial(selection)
    | AuthorRunEntry::InteractiveGraphTrial(selection) = request.entry
    {
        if selection.project != request.project || selection.project_revision != request.revision {
            return Err("试跑选择与原运行来源不一致".into());
        }
    }
    let input = match request.entry {
        AuthorRunEntry::Main => {
            crate::run_input::resolve_main(
                session,
                request.revision,
                request.policy,
                request.limits,
                context.clone(),
            )
            .await
        }
        AuthorRunEntry::Asset(asset) | AuthorRunEntry::UiTest(asset) => {
            crate::run_input::resolve_asset(
                session,
                asset,
                request.revision,
                request.policy,
                request.limits,
                context.clone(),
            )
            .await
        }
        AuthorRunEntry::GraphTrial(selection)
        | AuthorRunEntry::InteractiveGraphTrial(selection) => {
            crate::run_input::resolve_asset(
                session,
                selection.asset,
                request.revision,
                request.policy,
                request.limits,
                context.clone(),
            )
            .await
        }
    }
    .map_err(|error| error.to_string())?;
    if input.project != request.project
        || input.project_revision != request.revision
        || input.policy != request.policy
        || input.author_cursor != cursor
    {
        return Err("运行准备冻结来源与原请求不一致".into());
    }
    if matches!(request.entry, AuthorRunEntry::UiTest(_))
        && input
            .assets
            .get(&input.root)
            .is_none_or(|asset| asset.kind != db::AssetKind::Custom("ui".into()))
    {
        return Err("测试当前界面只接受UI资源".into());
    }
    context.check(0).map_err(|error| error.to_string())?;
    let specs = blueprint::builtin_operation_specs();
    let mut prepared = match request.entry {
        AuthorRunEntry::GraphTrial(selection) => {
            crate::run_compile::prepare_graph_trial_selection(Arc::new(input), &specs, selection)?
        }
        AuthorRunEntry::InteractiveGraphTrial(selection) => {
            crate::run_compile::prepare_interactive_graph_trial(Arc::new(input), &specs, selection)?
        }
        _ => crate::run_compile::prepare_run(Arc::new(input), &specs)?,
    };
    let (task_libraries, sync_libraries) =
        crate::frozen_function_input::prepare_functions_with_sync(
            &prepared,
            session,
            function_grants,
            context.clone(),
        )
        .await?;
    prepared.function_libraries = Arc::new(task_libraries);
    prepared.sync_functions = Arc::new(sync_libraries);
    if matches!(
        prepared.entry,
        crate::run_compile::RunEntryKind::Scene | crate::run_compile::RunEntryKind::Prefab
    ) {
        let key = prepared.frozen.root;
        let scene = crate::frozen_scene_input::prepare_scene_with_cache(
            &prepared.frozen,
            session,
            key,
            context.clone(),
            cache,
        )
        .await?;
        prepared.scenes.insert(key, Arc::new(scene));
    }
    context.check(0).map_err(|error| error.to_string())?;
    Ok(Arc::new(prepared))
}

/// Real product registry. Both GUI installation and a non-Widget Host use this
/// same built-in registration; it initializes no UiScene, GPU or audio device.
pub fn runtime_registry() -> Result<eui::WidgetFactoryRegistry, String> {
    cell_ui_eui::widget_registry().map_err(|error| error.to_string())
}

/// Complete original UI/Scene/behavior/constructor validation, on the caller's
/// thread with its real registry. prepare_metadata alone is intentionally absent.
pub fn prepare_player(
    input: &Arc<PreparedRunInput>,
    registry: &eui::WidgetFactoryRegistry,
) -> Result<Arc<cell_player::prepared::PreparedPlayerInput>, String> {
    crate::player_input::prepare(input, registry)
}

