//! GUI entrance settings use the same revisioned ProjectCommand as Agent/CLI.
use super::*;

pub(crate) fn main_entrypoint_policy() -> cell_project::ProjectEntrypointPolicy {
    crate::session_api::main_entrypoint_policy()
}

impl ProjectController {
    fn selected_entrypoint_asset(&self, entries: &[ProjectBrowserEntryRef]) -> Option<AssetId> {
        let [entry] = entries else { return None };
        let snapshot = self
            .resolve_entry_snapshot(entry, ProjectControllerErrorCode::StaleEntry)
            .ok()?;
        let ProjectEntryRef::Asset { id } = snapshot.key else {
            return None;
        };
        let ProjectEntryKind::Asset { asset_kind } = snapshot.kind else {
            return None;
        };
        main_entrypoint_policy()
            .allowed_kinds
            .contains(&asset_kind)
            .then_some(id)
    }

    pub fn can_set_main_entrypoint(&self, entries: &[ProjectBrowserEntryRef]) -> bool {
        // Do not compete with an exact resource-read/save receipt. Otherwise
        // menu eligibility uses only the cached projection below.
        if self.background_read_in_flight() || self.session_save_pending() {
            return false;
        }
        if !self.can_modify_project() || self.model.state != ProjectExplorerState::Ready {
            return false;
        }
        let [entry] = entries else { return false };
        if entry.source_id != PROJECT_BROWSER_SOURCE_ID
            || entry.entry_key.parse::<AssetId>().is_err()
        {
            return false;
        }
        let Some(item) = self
            .model
            .items
            .iter()
            .find(|item| item.key == entry.entry_key)
        else {
            return false;
        };
        // Menu eligibility is a disposable display projection, not authorization.
        // Execution below still resolves the selection against the live Session.
        main_entrypoint_policy()
            .allowed_kinds
            .into_iter()
            .any(|asset_kind| {
                eui_project::item_kind(&ProjectEntryKind::Asset { asset_kind }) == item.kind
            })
    }

    pub fn set_selected_main_entrypoint(
        &mut self,
        entries: &[ProjectBrowserEntryRef],
    ) -> ProjectControllerOutcome {
        let Some(asset) = self.selected_entrypoint_asset(entries) else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请选择当前项目的 Blueprint、UI 或 Scene 资源",
            );
        };
        self.set_main_entrypoint(Some(asset))
    }

    pub fn clear_main_entrypoint(&mut self) -> ProjectControllerOutcome {
        self.set_main_entrypoint(None)
    }

    fn set_main_entrypoint(&mut self, asset: Option<AssetId>) -> ProjectControllerOutcome {
        if !self.can_modify_project() {
            return scene_controller_error(
                if self.has_pending_operation() {
                    ProjectSessionErrorCode::Busy
                } else {
                    ProjectSessionErrorCode::ReadOnly
                },
                "项目当前不能修改主入口",
            );
        }
        let Some(session) = self.session.clone() else {
            return scene_controller_error(ProjectSessionErrorCode::NotFound, "请先打开项目");
        };
        let snapshot = match session.current_explorer_snapshot() {
            Ok(value) if value.project_id == session.manifest().project_id => value,
            Ok(_) => {
                return scene_controller_error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "入口项目已切换",
                );
            }
            Err(error) => return scene_port_outcome(error),
        };
        let revision = cell_project::ProjectRevision::new(snapshot.generation);
        self.set_main_entrypoint_at_revision(
            snapshot.project_id,
            self.application_session_generation(),
            revision,
            asset,
        )
    }

    /// A settings selection retains its read baseline; never silently rebase a form.
    pub(crate) fn set_main_entrypoint_at_revision(
        &mut self,
        project: ProjectId,
        session_generation: u64,
        revision: cell_project::ProjectRevision,
        asset: Option<AssetId>,
    ) -> ProjectControllerOutcome {
        if self.current_project_id() != Some(project)
            || self.application_session_generation() != session_generation
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "项目设置所属会话已改变，请重新打开",
            );
        }
        if !self.can_modify_project() {
            return scene_controller_error(
                if self.has_pending_operation() {
                    ProjectSessionErrorCode::Busy
                } else {
                    ProjectSessionErrorCode::ReadOnly
                },
                "请等待操作完成或切换到可写项目",
            );
        }
        let Some(session) = self.session.clone() else {
            return outcome("项目已关闭");
        };
        match session.current_explorer_snapshot() {
            Ok(snapshot)
                if snapshot.project_id == project && snapshot.generation == revision.value() => {}
            Ok(_) => {
                return scene_controller_error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "项目已更改，请刷新项目设置后重试",
                );
            }
            Err(error) => return scene_port_outcome(error),
        }
        let label = if asset.is_some() {
            "设置项目主入口"
        } else {
            "清空项目主入口"
        }
        .to_owned();
        let pending = format!("{label}…");
        #[cfg(feature = "memory-authoring-test")]
        {
            if let Err(error) = self.ensure_bound_authoring() {
                return scene_port_outcome(error);
            }
            if self.scene.authoring_mode == ProjectAuthoringMode::Session {
                let cursor = match session.edit_cursor() {
                    Ok(cursor) => cursor,
                    Err(error) => return scene_port_outcome(error),
                };
                // Keep the settings selection's original Published baseline.
                // Core authorizes and reduces this command against AcceptedRoot;
                // never publish pending bodies or retry through the durable path.
                return self.dispatch_task(
                    move || async move {
                        let result = session
                            .accept_session_edit(
                                cell_id::SystemIdGenerator.generate(),
                                ProjectCommand::SetEntrypoint {
                                    role: "main".into(),
                                    asset,
                                },
                                label.clone(),
                                revision,
                                cursor,
                            )
                            .await;
                        ProjectTaskEvent::SessionHistoryCompleted {
                            project,
                            session,
                            label,
                            result,
                            blueprint: None,
                            scene_selection: None,
                            effects: CommandCompletionEffects::default(),
                        }
                    },
                    pending,
                );
            }
        }
        self.dispatch_task(
            move || async move {
                match session
                    .execute_command_at_revision(
                        ProjectCommand::SetEntrypoint {
                            role: "main".into(),
                            asset,
                        },
                        label.clone(),
                        revision,
                    )
                    .await
                {
                    Ok(result) => ProjectTaskEvent::CommandCompleted {
                        result,
                        label,
                        effects: CommandCompletionEffects::default(),
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error)),
                }
            },
            pending,
        )
    }
}
