//! 控制器通用辅助：结果构造、错误码映射、会话适配器注册、快照模型投影及场景工具状态编解码。

use super::*;

pub(super) fn owns_document_view(kind: EditorKind) -> bool {
    matches!(
        kind,
        EditorKind::Ui
            | EditorKind::Blueprint
            | EditorKind::Scene
            | EditorKind::Prefab
            | EditorKind::Effect
    )
}

pub(super) fn is_raster_asset(kind: &AssetKind) -> bool {
    matches!(kind, AssetKind::Image | AssetKind::Texture)
}

pub(super) fn outcome(status: impl Into<String>) -> ProjectControllerOutcome {
    ProjectControllerOutcome {
        status: status.into(),
        ..ProjectControllerOutcome::default()
    }
}

pub(super) fn preview_pixels_outcome(
    status: impl Into<String>,
    pixels: PreviewPixelsChange,
) -> ProjectControllerOutcome {
    ProjectControllerOutcome {
        status: status.into(),
        preview_pixels: Some(pixels),
        ..Default::default()
    }
}

pub(super) fn completed_scene_import(mut outcome: ProjectControllerOutcome) -> ProjectControllerOutcome {
    outcome.scene_import_completed = true;
    outcome
}

pub(super) fn scene_controller_error(
    code: ProjectSessionErrorCode,
    message: impl Into<String>,
) -> ProjectControllerOutcome {
    controller_error(ProjectControllerErrorCode::Session(code), message)
}

pub(super) fn scene_port_outcome(error: ProjectSessionPortError) -> ProjectControllerOutcome {
    scene_controller_error(error.code(), error.to_string())
}

pub(super) fn controller_error(
    code: ProjectControllerErrorCode,
    status: impl Into<String>,
) -> ProjectControllerOutcome {
    ProjectControllerOutcome {
        status: status.into(),
        error_code: Some(code),
        ..ProjectControllerOutcome::default()
    }
}

pub(super) fn browser_state_write_warning(
    generation: Option<u64>,
    error: ProjectStoreError,
) -> ProjectControllerOutcome {
    let generation = generation
        .map(|generation| format!("（generation {generation}）"))
        .unwrap_or_default();
    controller_error(
        ProjectControllerErrorCode::Store(error.code()),
        format!("项目浏览器状态保存失败{generation}：{error}"),
    )
}

pub(super) fn stale_source(source_id: &str) -> ProjectControllerOutcome {
    controller_error(
        ProjectControllerErrorCode::StaleSource,
        format!("项目来源 {source_id} 已变化或尚未挂载"),
    )
}

pub(super) fn browser_entry(source_id: &str, entry_key: impl Into<String>) -> ProjectBrowserEntryRef {
    ProjectBrowserEntryRef {
        source_id: source_id.to_owned(),
        entry_key: entry_key.into(),
    }
}

pub(super) fn register_session_adapters(session: &dyn ProjectSessionPort) -> Result<(), String> {
    if session.document_session().is_some() {
        // The new provider authorized and decoded the selected domain before handoff.
        return Ok(());
    }
    crate::session_api::configure_product_session(session).map_err(|error| error.to_string())
}

#[cfg(test)]
pub(super) fn model_from_session(session: &dyn ProjectSessionPort) -> Result<ProjectExplorerModel, String> {
    model_from_session_projection(session, &BrowserProjection::Full)
}

#[cfg(test)]
pub(super) fn model_from_session_projection(
    session: &dyn ProjectSessionPort,
    projection: &BrowserProjection,
) -> Result<ProjectExplorerModel, String> {
    let snapshot =
        snapshot_from_session_projection(session, projection).map_err(|error| error.to_string())?;
    model_from_project_snapshot(session, &snapshot)
}

pub(super) fn document_metadata_from_snapshot(
    snapshot: &ProjectExplorerSnapshot,
) -> Vec<(AssetId, String, EditorKind)> {
    snapshot
        .entries
        .iter()
        .filter_map(|entry| {
            let ProjectEntryRef::Asset { id } = entry.key else {
                return None;
            };
            let ProjectEntryKind::Asset { asset_kind } = &entry.kind else {
                return None;
            };
            let kind = EditorRegistry::new()
                .route_asset(
                    asset_kind,
                    entry
                        .relative_path
                        .as_ref()
                        .map_or("", |path| path.as_str()),
                )
                .kind;
            (matches!(
                kind,
                EditorKind::Scene
                    | EditorKind::Prefab
                    | EditorKind::Ui
                    | EditorKind::Blueprint
                    | EditorKind::Material
                    | EditorKind::Model
                    | EditorKind::Effect
                    | EditorKind::RenderRecipe
            ) || is_raster_asset(asset_kind))
            .then(|| (id, entry.display_name.clone(), kind))
        })
        .collect()
}

pub(super) fn snapshot_from_session_projection(
    session: &dyn ProjectSessionPort,
    projection: &BrowserProjection,
) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
    match projection {
        BrowserProjection::Full => session.current_explorer_snapshot(),
        BrowserProjection::Directory(location) => {
            session.current_browser_snapshot(location.as_ref())
        }
    }
}

pub(super) fn model_from_project_snapshot(
    session: &dyn ProjectSessionPort,
    snapshot: &ProjectExplorerSnapshot,
) -> Result<ProjectExplorerModel, String> {
    let mut model = explorer_model(
        snapshot,
        session.history_state().map_err(|error| error.to_string())?,
    );
    let read_only =
        session.access_mode().map_err(|error| error.to_string())? == ProjectAccessMode::ReadOnly;
    if read_only {
        model.state = ProjectExplorerState::ReadOnly;
        model.can_undo = false;
        model.can_redo = false;
    }
    let document_scope = session.document_session().is_some();
    if document_scope {
        model.message = "项目目录".into();
    }
    if read_only || document_scope {
        let renamable = if document_scope && !read_only {
            session
                .renamable_document_folders()
                .map_err(|error| error.to_string())?
        } else {
            Default::default()
        };
        for (entry, item) in snapshot.entries.iter().zip(&mut model.items) {
            if read_only {
                item.capabilities.create = false;
            }
            item.capabilities.rename &= matches!(
                &entry.key,
                ProjectEntryRef::Folder { path } if renamable.contains(path.as_str())
            );
            item.capabilities.duplicate = false;
            item.capabilities.delete = false;
        }
    }
    Ok(model)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StoredSceneToolState {
    schema_id: String,
    schema_version: u32,
    state: FloatingToolPanelState,
}

#[cfg(test)]
pub(super) fn encode_scene_tool_state(state: &FloatingToolPanelState) -> Result<Vec<u8>, String> {
    state.validate().map_err(|error| error.to_string())?;
    serde_json::to_vec(&StoredSceneToolState {
        schema_id: "cell.scene-tool-state".into(),
        schema_version: 1,
        state: *state,
    })
    .map_err(|error| error.to_string())
}

pub(super) fn decode_scene_tool_state(bytes: &[u8]) -> Result<FloatingToolPanelState, String> {
    if bytes.len() > 16 * 1024 {
        return Err("偏好数据超过大小限制".into());
    }
    let stored: StoredSceneToolState =
        serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    if stored.schema_id != "cell.scene-tool-state" || stored.schema_version != 1 {
        return Err("不支持的偏好版本".into());
    }
    stored.state.validate().map_err(|error| error.to_string())?;
    Ok(stored.state)
}

pub(super) async fn read_browser_state(
    provider: &ProjectStoreProviderHandle,
    project: ProjectId,
) -> Option<ProjectBrowserViewState> {
    provider
        .read_user_state(project, PROJECT_BROWSER_VIEW_STATE_KEY)
        .await
        .ok()
        .flatten()
        .and_then(|bytes| decode_browser_state(&bytes))
}

pub(super) async fn read_scene_tool_state(
    provider: &ProjectStoreProviderHandle,
    project: ProjectId,
) -> (Option<FloatingToolPanelState>, Option<String>) {
    match provider
        .read_user_state(project, SCENE_TOOL_STATE_KEY)
        .await
    {
        Ok(None) => (None, None),
        Ok(Some(bytes)) => match decode_scene_tool_state(&bytes) {
            Ok(state) => (Some(state), None),
            Err(error) => (
                None,
                Some(format!("场景工具偏好无效，使用默认布局：{error}")),
            ),
        },
        Err(error) => (
            None,
            Some(format!("场景工具偏好读取失败，使用默认布局：{error}")),
        ),
    }
}

pub(super) fn scene_tool_write_warning(error: ProjectStoreError) -> ProjectControllerOutcome {
    controller_error(
        ProjectControllerErrorCode::Store(error.code()),
        format!("场景工具偏好保存失败：{error}"),
    )
}
