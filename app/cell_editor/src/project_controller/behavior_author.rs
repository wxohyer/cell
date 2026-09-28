//! Explicit author-format migration shared by the GUI and public Command clients.
use super::*;

/// A newly created, empty project may initialize its format before any author resource
/// exists. Opening an existing project never calls this path.
pub(super) async fn initialize_new_editor_project(
    session: &dyn ProjectSessionPort,
) -> Result<(), String> {
    register_session_adapters(session)?;
    let catalog = session.current_catalog().map_err(|e| e.to_string())?;
    if !catalog.assets.is_empty() || !catalog.retired_assets.is_empty() {
        return Err("新项目初始化收到非空资源目录".into());
    }
    let revision = cell_project::ProjectRevision::new(
        session
            .current_explorer_snapshot()
            .map_err(|e| e.to_string())?
            .generation,
    );
    let prepared = session
        .prepare_domain_migration(Vec::new(), "初始化新项目内嵌蓝图格式".into(), revision)
        .await
        .map_err(|e| e.to_string())?;
    let result = session
        .apply_domain_migration(prepared)
        .await
        .map_err(|e| e.to_string())?;
    if !matches!(
        result.status,
        ProjectCommandStatus::Applied | ProjectCommandStatus::Validated
    ) {
        return Err(format!("新项目格式初始化失败：{:?}", result.diagnostics));
    }
    Ok(())
}

impl ProjectController {
    pub fn migrate_embedded_behavior_format(&mut self) -> ProjectControllerOutcome {
        if !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::Busy, "项目当前不能迁移格式");
        }
        let Some(session) = self.session.clone() else {
            return scene_controller_error(ProjectSessionErrorCode::NotFound, "请先打开项目");
        };
        let catalog = match session.current_catalog() {
            Ok(catalog) => catalog,
            Err(error) => return scene_port_outcome(error),
        };
        let assets: Vec<_> = catalog
            .assets
            .values()
            .filter(|asset| {
                matches!(
                    asset.kind,
                    AssetKind::Blueprint | AssetKind::Scene | AssetKind::Prefab
                ) || asset.kind == AssetKind::Custom("ui".into())
            })
            .map(|asset| asset.id)
            .collect();
        if assets.len() > 4096 {
            return scene_controller_error(
                ProjectSessionErrorCode::BudgetExceeded,
                "项目的可迁移资源超过 4096，请通过公开迁移命令分批迁移",
            );
        }
        let current = match session.current_explorer_snapshot() {
            Ok(snapshot) if snapshot.project_id == catalog.project_id => snapshot,
            Ok(_) => {
                return scene_controller_error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "迁移目标项目已变化",
                );
            }
            Err(error) => return scene_port_outcome(error),
        };
        let revision = cell_project::ProjectRevision::new(current.generation);
        self.dispatch_task(
            move || async move {
                let result = async {
                    let prepared = session
                        .prepare_domain_migration(
                            assets,
                            "升级内嵌蓝图格式（保留备份、归档旧历史）".into(),
                            revision,
                        )
                        .await?;
                    session.apply_domain_migration(prepared).await
                }
                .await;
                match result {
                    Ok(result) => ProjectTaskEvent::CommandCompleted {
                        result,
                        label: "升级内嵌蓝图格式（备份并归档旧历史）".into(),
                        effects: CommandCompletionEffects::default(),
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error)),
                }
            },
            "正在准备内嵌蓝图格式迁移（备份并归档旧历史）…".into(),
        )
    }
}
