//! Device-independent Effect import and binding intents. Project remains the author authority.
use super::*;
use cell_3d::asset::AssetRef;
use cell_3d::document::{EffectComponent, SceneComponentId, SceneComponentKind};
use cell_id::IdGeneratorExt;
use cell_project::{
    CandidateAssetKey, ImportAssetIdentity, ImportAssetTarget, ImportDocumentContext,
    ProjectDomainAdapter, ProjectRevision,
};
use std::collections::BTreeMap;

const OP: &str = "import Effect descriptor";
impl ProjectController {
    /// Editable Effects follow the confirmed author at the Scene's revision.
    /// This directory selection grants no permission to read a definition.
    pub fn scene_effect_options(&self) -> Result<Vec<(AssetRef, String)>, String> {
        let snapshot = self.current_scene_snapshot().map_err(|e| e.status)?;
        let catalog = self.current_catalog()?;
        if catalog.project_id != snapshot.project {
            return Err("特效资源列表不属于当前项目".into());
        }
        let session = self.session.as_ref().ok_or("未打开项目")?;
        let mut result = Vec::new();
        for asset in catalog
            .assets
            .values()
            .filter(|a| a.kind == scene_editor::effect_asset_kind())
        {
            let revision = if session.document_session().is_some() {
                None
            } else {
                let Some(revision) = asset.current_revision else {
                    continue;
                };
                match catalog.revisions.get(&revision) {
                    Some(record) if record.asset_id == asset.id && record.id == revision => {}
                    _ => return Err("特效资源版本身份不一致".into()),
                }
                Some(revision)
            };
            if result.len() >= 2048 {
                return Err("特效资源过多，超出列表预算".into());
            }
            let label = if asset.display_name.trim().is_empty() {
                asset.path.as_str().to_owned()
            } else {
                format!("{} · {}", asset.display_name, asset.path.as_str())
            };
            result.push((
                AssetRef {
                    asset: asset.id,
                    revision,
                },
                label,
            ));
        }
        if session.document_session().is_some() && !result.is_empty() {
            let assets = result
                .iter()
                .map(|(reference, _)| reference.asset)
                .collect::<Vec<_>>();
            session
                .authorize_asset_views(snapshot.project, &assets, snapshot.project_revision)
                .map_err(|cause| cause.to_string())?;
        }
        result.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
        Ok(result)
    }
    /// Exact project revision and view permission precede exposing asset paths in the chooser.
    pub(crate) fn effect_alias_options(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
        kinds: &[db::AssetKind],
    ) -> Result<Vec<(db::AssetKind, db::AssetId, String)>, String> {
        self.validate_effect_alias_origin(project, revision)?;
        let session = self.session.as_ref().ok_or("未打开项目")?;
        let catalog = self.current_catalog()?;
        if catalog.project_id != project {
            return Err("特效别名不属于当前项目".into());
        }
        let mut options = Vec::new();
        for asset in catalog.assets.values().filter(|a| kinds.contains(&a.kind)) {
            match session.authorize_asset_views(project, &[asset.id], revision) {
                Ok(()) => {}
                Err(error) if error.code() == ProjectSessionErrorCode::PermissionDenied => continue,
                Err(error) => return Err(error.to_string()),
            }
            if options.len() >= 2048 {
                return Err("可绑定资源超过 2048 个，请改用含依赖的 .cellpack 资源包".into());
            }
            options.push((asset.kind.clone(), asset.id, asset.path.as_str().to_owned()));
        }
        self.validate_effect_alias_origin(project, revision)?;
        options.sort_by(|a, b| a.2.cmp(&b.2).then(a.1.cmp(&b.1)));
        Ok(options)
    }

    pub(crate) fn validate_effect_alias_origin(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
    ) -> Result<(), String> {
        let session = self.session.as_ref().ok_or("未打开项目")?;
        if session.document_session().is_none() || !self.can_modify_project() {
            return Err("请在可写的文档工程中导入特效".into());
        }
        if session.manifest().project_id != project
            || session
                .current_project_revision()
                .map_err(|e| e.to_string())?
                != revision
        {
            return Err("项目已改变，请重新选择要导入的特效".into());
        }
        Ok(())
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
        self.import_effect_descriptor_at(project, destination, name, bytes, aliases, None)
    }

    pub(crate) fn import_effect_descriptor_at(
        &mut self,
        project: ProjectId,
        destination: ProjectEntryRef,
        name: String,
        bytes: Vec<u8>,
        aliases: BTreeMap<String, ImportAssetTarget>,
        expected: Option<ProjectRevision>,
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
            || !name.to_ascii_lowercase().ends_with(".fx")
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                "请选择单个 .fx 文件",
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
        if let Some(expected) = expected {
            if expected != revision {
                return scene_controller_error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "项目已改变，请重新选择要导入的特效",
                );
            }
            let mut assets = Vec::with_capacity(aliases.len());
            for target in aliases.values() {
                let ImportAssetTarget::Existing(identity) = target else {
                    return scene_controller_error(
                        ProjectSessionErrorCode::InvalidRequest,
                        "特效别名必须绑定当前项目中的资源",
                    );
                };
                assets.push(identity.asset);
            }
            assets.sort_unstable();
            assets.dedup();
            if let Err(error) = session.authorize_asset_views(project, &assets, revision) {
                return scene_port_outcome(error);
            }
        }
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
        if session.document_session().is_none() {
            return scene_controller_error(
                ProjectSessionErrorCode::Unsupported,
                "请在文档工程中导入特效",
            );
        }
        let context = OperationContext::default();
        self.scene_import_cancel = Some(context.cancellation.clone());
        self.import_document_effect(
            session,
            revision,
            destination,
            candidate,
            format!("导入特效 {name}"),
            context,
        )
    }

    fn import_document_effect(
        &mut self,
        session: ProjectSessionHandle,
        revision: ProjectRevision,
        destination: ProjectEntryRef,
        candidate: cell_project::ImportCandidateAsset,
        label: String,
        context: OperationContext,
    ) -> ProjectControllerOutcome {
        let path = match destination {
            ProjectEntryRef::Folder { path } => {
                db::AssetPath::new(format!("{}/{}", path.as_str(), candidate.path.as_str()))
            }
            _ => Ok(candidate.path),
        };
        let path = match path {
            Ok(path) => path,
            Err(error) => {
                self.scene_import_cancel = None;
                return scene_controller_error(
                    ProjectSessionErrorCode::InvalidRequest,
                    error.to_string(),
                );
            }
        };
        let mut ids = cell_id::SystemIdGenerator;
        let command_id = ids.generate();
        let asset = ids.generate();
        let asset_revision = ids.generate();
        let project = session.manifest().project_id;
        let bindings = candidate
            .bindings
            .into_iter()
            .map(|(slot, target)| match target {
                ImportAssetTarget::Existing(identity) => Ok((slot, identity)),
                _ => Err("单个特效只能引用项目中已有的资源".to_owned()),
            })
            .collect::<Result<BTreeMap<_, _>, _>>();
        let document = bindings.and_then(|bindings| {
            // 只规范化描述符。资源身份、访问权限和已保存版本由项目命令校验。
            scene_editor::EffectAdapter::new()
                .prepare_import_document(
                    &candidate.document,
                    &ImportDocumentContext {
                        destination_project: Some(project),
                        identity: ImportAssetIdentity {
                            asset,
                            revision: Some(asset_revision),
                        },
                        kind: &candidate.kind,
                        blobs: &[],
                        bindings: &bindings,
                    },
                )
                .map_err(|error| error.to_string())
        });
        let bytes = match document {
            Ok(bytes) => bytes,
            Err(error) => {
                self.scene_import_cancel = None;
                return scene_controller_error(ProjectSessionErrorCode::InvalidRequest, error);
            }
        };
        let command = ProjectCommand::ImportDocumentResources {
            resources: vec![cell_project::ProjectDocumentResourceImport {
                asset: db::AssetImport {
                    id: asset,
                    kind: candidate.kind,
                    path,
                    display_name: candidate.display_name,
                    tags: candidate.tags,
                    message: label.clone(),
                    bytes,
                },
                revision: asset_revision,
                blobs: Vec::new(),
            }],
        };
        let generation = self.session_binding_generation;
        let pending = format!("{label}…");
        let result = self.dispatch_task(
            move || async move {
                let result = async {
                    context.check(0).map_err(|error| {
                        ProjectSessionPortError::new(
                            ProjectSessionErrorCode::Cancelled,
                            OP,
                            error.to_string(),
                        )
                    })?;
                    // 描述符已由 Effect 域校验，文档会话负责准入、资源发布和原命令回执。
                    let document = session.document_session().expect("文档工程会话");
                    crate::session_api::execute_document_resource_command(
                        document, revision, command_id, command,
                    )
                    .await
                    .map(|(result, _)| result)
                    .map_err(|failure| match failure.ticket {
                        Some(ticket) => ProjectSessionPortError::new(
                            failure.error.code(),
                            OP,
                            format!(
                                "{}；请按原票据核实导入结果：{}",
                                failure.error,
                                serde_json::to_string(&ticket).expect("原命令票据")
                            ),
                        ),
                        None => failure.error,
                    })
                }
                .await;
                ProjectTaskEvent::PackageImportCompleted {
                    project,
                    session,
                    generation,
                    label,
                    result,
                }
            },
            pending,
        );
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
    fn scene_effect_options(&self) -> Result<Vec<(AssetRef, String)>, String> {
        ProjectController::scene_effect_options(self)
    }
    fn effect_preview(
        &self,
        reference: AssetRef,
    ) -> Option<Arc<scene_editor::AssetResourceSnapshot>> {
        self.binding_preview_data(reference)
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
    fn request_effect_preview(&mut self, reference: AssetRef) {
        self.request_binding_preview(reference);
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
