//! Device-independent Effect import and binding intents. Project remains the author authority.
use super::*;
use cell_3d::document::{EffectComponent, SceneComponentId, SceneComponentKind};
use cell_project::{
    CandidateAssetKey, ImportAssetTarget, ImportBudget, ImportCandidateGraph, ImportRun,
    ProjectRevision,
};
use std::collections::BTreeMap;

const OP: &str = "import Effect descriptor";
impl ProjectController {
    /// Saved Effect metadata at the current Scene read baseline. Payload loading is separately
    /// authorized by AssetResourceSnapshot; callers retain this snapshot revision for editing.
    pub fn scene_effect_options(
        &self,
    ) -> Result<Vec<(cell_3d::projection::ResourceVersion, String)>, String> {
        let snapshot = self.current_scene_snapshot().map_err(|e| e.status)?;
        let catalog = self.current_catalog()?;
        if catalog.project_id != snapshot.project {
            return Err("特效资源列表不属于当前项目".into());
        }
        let mut result = Vec::new();
        for asset in catalog
            .assets
            .values()
            .filter(|a| a.kind == scene_editor::effect_asset_kind())
        {
            let Some(revision) = asset.current_revision else {
                continue;
            };
            if catalog
                .revisions
                .get(&revision)
                .is_none_or(|r| r.asset_id != asset.id || r.id != revision)
            {
                return Err("特效资源版本身份不一致".into());
            }
            if result.len() >= 2048 {
                return Err("特效资源过多，超出列表预算".into());
            }
            let label = if asset.display_name.trim().is_empty() {
                asset.path.as_str().to_owned()
            } else {
                format!("{} · {}", asset.display_name, asset.path.as_str())
            };
            result.push((
                cell_3d::projection::ResourceVersion {
                    asset: asset.id,
                    revision,
                },
                label,
            ));
        }
        self.current_scene_snapshot().map_err(|e| e.status)?;
        result.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
        Ok(result)
    }
    /// The caller supplies authorized bytes and explicit resource aliases, never inferred disk paths.
    pub fn import_effect_descriptor(
        &mut self,
        project: ProjectId,
        destination: ProjectEntryRef,
        name: String,
        bytes: Vec<u8>,
        aliases: BTreeMap<String, ImportAssetTarget>,
    ) -> ProjectControllerOutcome {
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候再导入特效",
            );
        }
        if !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let Some(session) = self.session.clone() else {
            return scene_controller_error(ProjectSessionErrorCode::InvalidTarget, "未打开项目");
        };
        if session.manifest().project_id != project {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "导入特效的项目已改变",
            );
        }
        if bytes.len() > cell_3d::asset::MAX_DESCRIPTOR_BYTES {
            return scene_controller_error(
                ProjectSessionErrorCode::BudgetExceeded,
                "特效描述超过 1 MiB 限制",
            );
        }
        if name.is_empty()
            || name.contains('/')
            || name.contains('\\')
            || !name.to_ascii_lowercase().ends_with(".celleffect")
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                "请选择单个 .celleffect 文件",
            );
        }
        match &destination {
            ProjectEntryRef::Project { id } if *id == project => {}
            ProjectEntryRef::Folder { .. } => {
                let entry = browser_entry(PROJECT_BROWSER_SOURCE_ID, entry_key(&destination));
                match self.resolve_destination(Some(&entry)) {
                    Ok(current) if current == destination => {}
                    Ok(_) => {
                        return scene_controller_error(
                            ProjectSessionErrorCode::InvalidTarget,
                            "特效导入目标目录已改变",
                        );
                    }
                    Err(error) => return error,
                }
            }
            _ => {
                return scene_controller_error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "特效导入目标必须是当前项目的目录",
                );
            }
        }
        let current = match session.current_explorer_snapshot() {
            Ok(current) if current.project_id == project => current,
            Ok(_) => {
                return scene_controller_error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "项目身份不一致",
                );
            }
            Err(error) => return scene_port_outcome(error),
        };
        let revision = ProjectRevision::new(current.generation);
        let candidate = match db::AssetPath::new(&name)
            .map_err(|e| e.to_string())
            .and_then(|path| {
                scene_editor::effect_import_candidate(
                    &bytes,
                    CandidateAssetKey::new("effect").expect("built-in key"),
                    path,
                    &aliases,
                )
                .map_err(|e| e.to_string())
            }) {
            Ok(candidate) => candidate,
            Err(error) => {
                return scene_controller_error(ProjectSessionErrorCode::InvalidRequest, error);
            }
        };
        #[cfg(feature = "memory-authoring-test")]
        let author_cursor = if self.scene.authoring_mode == ProjectAuthoringMode::Session {
            match session.edit_cursor() {
                Ok(cursor) => Some(cursor),
                Err(error) => return scene_port_outcome(error),
            }
        } else {
            None
        };
        let context = OperationContext::default();
        self.scene_import_cancel = Some(context.cancellation.clone());
        let label = format!("导入特效 {name}");
        let pending = format!("{label}…");
        let generation = self.session_binding_generation;
        let result=self.dispatch_task(move||async move {
            let run=match session.begin_import(ImportBudget{chunk_bytes:1,total_bytes:1,chunks:1},revision,context.clone()).await {Ok(run)=>run,Err(error)=>return ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error))};
            let prepare=async {
                let seal=session.seal_import(&run,context.clone()).await?;
                let prepared=session.prepare_import_graph(seal,ImportCandidateGraph{assets:vec![candidate], ..Default::default()},destination,label.clone(),revision,context.clone()).await?;
                context.check(0).map_err(|e|ProjectSessionPortError::new(ProjectSessionErrorCode::Cancelled,OP,e.to_string()))?;
                Ok::<_,ProjectSessionPortError>(prepared)
            }.await;
            let prepared=match prepare {Ok(prepared)=>prepared,Err(error)=>return ProjectTaskEvent::Failed(ProjectTaskFailure::Session(cancel_failed_import(session.as_ref(),&run,error).await))};
            let command_id=prepared.preview().command_id;
            #[cfg(feature = "memory-authoring-test")]
            if let Some(cursor) = author_cursor {
                return match session.accept_prepared_session_edit(prepared, cursor).await {
                    Ok(accepted) => {
                        if accepted.status != cell_project::ProjectSessionEditStatus::AcceptedInSession
                            && let Err(error) = session.cancel_import(&run, OperationContext::default()).await {
                                return ProjectTaskEvent::Failed(ProjectTaskFailure::Session(ProjectSessionPortError::new(error.code(), OP, format!("特效未被会话接受，暂存清理失败：{error}"))));
                        }
                        ProjectTaskEvent::SessionHistoryCompleted {
                            project,
                            session,
                            label,
                            result: Ok(accepted),
                            blueprint: None,
                            scene_selection: None,
                            effects: CommandCompletionEffects::default(),
                        }
                    }
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(ProjectSessionPortError::new(error.code(), OP, format!("{error}；命令 {command_id} 的会话导入结果尚未确认，请刷新项目检查，未自动重试")))),
                };
            }
            match session.apply_prepared(prepared).await {
                Ok(applied)=>{
                    // A definite acceptance also owns its staging, even before Saved.
                    if !matches!(applied.status,ProjectCommandStatus::Applied|ProjectCommandStatus::AcceptedInSession)
                        && let Err(error)=session.cancel_import(&run,OperationContext::default()).await {
                            return ProjectTaskEvent::Failed(ProjectTaskFailure::Session(ProjectSessionPortError::new(error.code(),OP,format!("特效未导入，暂存清理失败：{error}"))));
                        }
                    ProjectTaskEvent::PackageImportCompleted{project,session,generation,label,result:Ok(applied)}
                },
                // A transport/provider error may follow publication. Retain the run for recovery,
                // report the command identity, and never retry or claim the import was cancelled.
                Err(error)=>ProjectTaskEvent::Failed(ProjectTaskFailure::Session(ProjectSessionPortError::new(error.code(),OP,format!("{error}；命令 {command_id} 的导入结果尚未确认，请刷新项目检查，未自动重试")))),
            }
        },pending);
        if result.error_code.is_some() {
            self.scene_import_cancel = None;
        }
        result
    }

    pub fn scene_set_effect_at_revision(
        &mut self,
        target: SceneEditTarget,
        author_revision: u64,
        component: SceneComponentId,
        effect: EffectComponent,
    ) -> ProjectControllerOutcome {
        let snapshot = match self.effect_edit_baseline(target, author_revision) {
            Ok(snapshot) => snapshot,
            Err(error) => return error,
        };
        let Some(owner) = snapshot.scene.components.get(&component) else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "特效组件不属于当前场景",
            );
        };
        if !matches!(owner.kind, SceneComponentKind::Effect(_))
            || self.scene_selected_entity() != Some(owner.entity)
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "特效编辑目标或选择已改变",
            );
        }
        self.execute_scene_edit(
            SceneEditRequest::SetEffect { component, effect },
            "修改特效绑定",
            false,
        )
    }
    pub fn scene_add_effect_at_revision(
        &mut self,
        target: SceneEditTarget,
        author_revision: u64,
        entity: SceneEntityId,
        effect: EffectComponent,
    ) -> ProjectControllerOutcome {
        let snapshot = match self.effect_edit_baseline(target, author_revision) {
            Ok(snapshot) => snapshot,
            Err(error) => return error,
        };
        if !snapshot.scene.entities.contains_key(&entity)
            || self.scene_selected_entity() != Some(entity)
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "特效挂载实体或选择已改变",
            );
        }
        self.execute_scene_edit(
            SceneEditRequest::AddEffect { entity, effect },
            "添加特效绑定",
            false,
        )
    }
    pub fn scene_set_section_at_revision(
        &mut self,
        target: SceneEditTarget,
        author_revision: u64,
        entity: SceneEntityId,
        plane: Option<cell_3d::document::SceneSectionPlane>,
    ) -> ProjectControllerOutcome {
        let snapshot = match self.effect_edit_baseline(target, author_revision) {
            Ok(snapshot) => snapshot,
            Err(error) => return error,
        };
        if !snapshot.scene.entities.contains_key(&entity)
            || self.scene_selected_entity() != Some(entity)
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "剖切实体或选择已变化",
            );
        }
        self.execute_scene_edit(
            SceneEditRequest::SetSectionPlane { entity, plane },
            "修改局部剖切平面",
            false,
        )
    }
    fn effect_edit_baseline(
        &self,
        target: SceneEditTarget,
        author_revision: u64,
    ) -> Result<&SceneResourceSnapshot, ProjectControllerOutcome> {
        let snapshot = self.current_scene_snapshot()?;
        if snapshot.project != target.project
            || snapshot.scene_asset != target.scene
            || snapshot.project_revision != target.expected_project_revision
            || snapshot.author_revision != author_revision
        {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "特效编辑的场景或读取基线已改变，请刷新后重试",
            ));
        }
        Ok(snapshot)
    }
}

impl scene_editor_frontend::effect_binding_dialog::EffectBindingHost for ProjectController {
    fn scene_snapshot(&self) -> Option<&SceneResourceSnapshot> {
        ProjectController::scene_snapshot(self)
    }
    fn current_project_id(&self) -> Option<ProjectId> {
        ProjectController::current_project_id(self)
    }
    fn active_scene_asset(&self) -> Option<AssetId> {
        ProjectController::active_scene_asset(self)
    }
    fn scene_selected_entity(&self) -> Option<SceneEntityId> {
        ProjectController::scene_selected_entity(self)
    }
    fn has_project_write_access(&self) -> bool {
        ProjectController::has_project_write_access(self)
    }
    fn can_modify_project(&self) -> bool {
        ProjectController::can_modify_project(self)
    }
    fn scene_effect_options(
        &self,
    ) -> Result<Vec<(cell_3d::projection::ResourceVersion, String)>, String> {
        ProjectController::scene_effect_options(self)
    }
    fn effect_preview(&self, asset: AssetId) -> Option<Arc<scene_editor::AssetResourceSnapshot>> {
        match ProjectController::model_preview_data(self, asset)?.as_ref() {
            ModelPreviewData::Effect(snapshot) => Some(snapshot.clone()),
            _ => None,
        }
    }
    fn effect_preview_error(&self, asset: AssetId) -> Option<&str> {
        if ProjectController::model_preview_data(self, asset)
            .is_some_and(|data| !matches!(data.as_ref(), ModelPreviewData::Effect(_)))
        {
            Some("所选资源不是可绑定的特效文件")
        } else {
            ProjectController::model_preview_error(self, asset)
        }
    }
    fn request_effect_preview(&mut self, asset: AssetId) {
        ProjectController::request_model_preview(self, asset);
    }
    fn set_effect_at_revision(
        &mut self,
        target: SceneEditTarget,
        author_revision: u64,
        component: SceneComponentId,
        effect: EffectComponent,
    ) -> Result<(), String> {
        let outcome = ProjectController::scene_set_effect_at_revision(
            self,
            target,
            author_revision,
            component,
            effect,
        );
        outcome.error_code.map_or(Ok(()), |_| Err(outcome.status))
    }
    fn add_effect_at_revision(
        &mut self,
        target: SceneEditTarget,
        author_revision: u64,
        entity: SceneEntityId,
        effect: EffectComponent,
    ) -> Result<(), String> {
        let outcome = ProjectController::scene_add_effect_at_revision(
            self,
            target,
            author_revision,
            entity,
            effect,
        );
        outcome.error_code.map_or(Ok(()), |_| Err(outcome.status))
    }
}
async fn cancel_failed_import(
    port: &dyn ProjectSessionPort,
    run: &ImportRun,
    error: ProjectSessionPortError,
) -> ProjectSessionPortError {
    match port.cancel_import(run, OperationContext::default()).await {
        Ok(()) => error,
        Err(cleanup) => ProjectSessionPortError::new(
            error.code(),
            OP,
            format!("{error}；暂存清理失败：{cleanup}"),
        ),
    }
}
