use cell_3d::document::SceneEntityId;
#[cfg(not(target_arch = "wasm32"))]
use cell_3d::document::SceneTransform;
#[cfg(not(target_arch = "wasm32"))]
use cell_id::{IdGeneratorExt, SystemIdGenerator};
#[cfg(not(target_arch = "wasm32"))]
use cell_project::{
    DesktopProjectSession, ProjectChange, ProjectCommand, ProjectCommandResult,
    ProjectCommandStatus, ProjectEntryKind, ProjectEntryRef, ProjectSessionCommandPort,
};
#[cfg(not(target_arch = "wasm32"))]
use cell_semantics::{
    SemanticActionRequest, SemanticChange, SemanticIdentity, SemanticName, SemanticRequestId,
    SemanticValue,
};
#[cfg(not(target_arch = "wasm32"))]
use cell_storage::OperationContext;
use db::AssetId;
#[cfg(not(target_arch = "wasm32"))]
use db::AssetKind;
use eui::TreeViewState;
use eui_components::{ProjectExplorerAction, ProjectExplorerModel};
pub use eui_project::ProjectExplorerOutcome as ProjectControllerOutcome;
use eui_project::{ProjectExplorerHarness, outcome};
use scene_editor::SceneResourceSnapshot;
#[cfg(not(target_arch = "wasm32"))]
use std::collections::BTreeMap;
use std::sync::Arc;

/// The native picker must enforce this before allocating the selected file's bytes.
#[cfg(not(target_arch = "wasm32"))]
pub const MAX_GLB_BYTES: u64 = 64 * 1024 * 1024;

pub struct ProjectController {
    explorer: ProjectExplorerHarness,
    scene_asset: Option<AssetId>,
    selected_entity: Option<SceneEntityId>,
    selected_prefab: Option<AssetId>,
    // Auto-open only before any Scene has been selected. Deletion must not switch documents.
    #[cfg(not(target_arch = "wasm32"))]
    auto_select_scene: bool,
    snapshot: Option<SceneResourceSnapshot>,
    snapshot_error: Option<String>,
    #[cfg(not(target_arch = "wasm32"))]
    semantic_ids: SystemIdGenerator,
}
impl ProjectController {
    pub fn new() -> Self {
        Self::from_explorer(ProjectExplorerHarness::new(
            env!("CARGO_PKG_NAME"),
            vec![
                Arc::new(scene_editor::SceneProjectAdapter::new()),
                Arc::new(scene_editor::PrefabProjectAdapter::new()),
                Arc::new(scene_editor::ThreeDResourceAdapter::new()),
                Arc::new(scene_editor::ImportRecordAdapter::new()),
            ],
        ))
    }
    fn from_explorer(explorer: ProjectExplorerHarness) -> Self {
        let mut controller = Self {
            explorer,
            scene_asset: None,
            selected_entity: None,
            selected_prefab: None,
            #[cfg(not(target_arch = "wasm32"))]
            auto_select_scene: true,
            snapshot: None,
            snapshot_error: None,
            #[cfg(not(target_arch = "wasm32"))]
            semantic_ids: SystemIdGenerator,
        };
        let _ = controller.refresh_scene_snapshot();
        controller
    }
    pub fn model(&self) -> &ProjectExplorerModel {
        self.explorer.model()
    }
    pub fn restored_tree_state(&self) -> Option<TreeViewState> {
        self.explorer.restored_tree_state()
    }
    pub fn save_tree_state(&self, state: &TreeViewState) -> Result<(), String> {
        self.explorer.save_tree_state(state)
    }
    pub fn scene_asset_id(&self) -> Option<AssetId> {
        self.scene_asset
    }
    pub fn selected_entity(&self) -> Option<SceneEntityId> {
        self.selected_entity
    }
    pub fn selected_prefab(&self) -> Option<AssetId> {
        self.selected_prefab
    }
    /// Last successful immutable input. On failure it may belong to the previous selected Scene;
    /// the host must display `snapshot_error` and must not label it as the newly selected Scene.
    pub fn snapshot(&self) -> Option<&SceneResourceSnapshot> {
        self.snapshot.as_ref()
    }
    pub fn snapshot_error(&self) -> Option<&str> {
        self.snapshot_error.as_deref()
    }

    pub fn select_entity(&mut self, entity: SceneEntityId) -> Result<(), String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.validate_selections()?;
            let (session, asset) = self.scene_asset().ok_or("请先明确选择 Scene")?;
            let copy = session
                .read_domain_document(asset)
                .map_err(|e| e.to_string())?;
            let scene = scene_editor::SceneProjectAdapter::new()
                .decode(&copy.bytes)
                .map_err(|e| e.to_string())?;
            if !scene.entities.contains_key(&entity) {
                return Err("实体不属于当前 Scene".into());
            }
            self.selected_entity = Some(entity);
            Ok(())
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = entity;
            Err("Web Scene 写会话尚未接入".into())
        }
    }

    /// Edits one selected author entity through the existing complete-TRS semantic transaction.
    pub fn set_translation_axis(&mut self, axis: usize, value: f64) -> ProjectControllerOutcome {
        if axis >= 3 || !value.is_finite() {
            return outcome("平移轴或数值无效");
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Err(error) = self.validate_selections() {
                return outcome(error);
            }
            let Some((session, asset)) = self.scene_asset() else {
                return outcome("请先明确选择一个 Scene");
            };
            let Some(entity) = self.selected_entity else {
                return outcome("请先选择当前 Scene 的实体");
            };
            let copy = match session.read_domain_document(asset) {
                Ok(copy) => copy,
                Err(error) => return outcome(error.to_string()),
            };
            let scene = match scene_editor::SceneProjectAdapter::new().decode(&copy.bytes) {
                Ok(scene) => scene,
                Err(error) => return outcome(error.to_string()),
            };
            let Some(mut transform) = scene.transform(entity).cloned() else {
                return outcome("选中实体已不存在");
            };
            if transform.translation[axis] == value {
                return outcome("平移值未变化");
            }
            transform.translation[axis] = value;
            let command = self.scene_semantic_command(
                asset,
                copy.revision,
                scene_editor::entity_ref(asset, entity),
                "scene.transform_set",
                scene_transform_arguments(transform),
            );
            self.execute_scene_project(
                command,
                "设置实体平移",
                Some(format!("scene.translation:{asset}:{entity}:{axis}")),
            )
        }
        #[cfg(target_arch = "wasm32")]
        {
            outcome("Web Scene 写会话尚未接入")
        }
    }

    pub fn refresh_scene_snapshot(&mut self) -> Result<(), String> {
        #[cfg(not(target_arch = "wasm32"))]
        let loaded = (|| {
            self.validate_selections()?;
            let (session, asset) = self
                .scene_asset()
                .ok_or("请明确选择一个 Scene；多 Scene 项目不会自动猜测")?;
            pollster::block_on(SceneResourceSnapshot::load(
                session.as_ref(),
                session.manifest().project_id,
                asset,
                session.revision(),
                scene_editor::SceneSnapshotLimits::default(),
                OperationContext::default(),
                self.snapshot.as_ref(),
            ))
            .map_err(|error| error.to_string())
        })();
        #[cfg(target_arch = "wasm32")]
        let loaded: Result<SceneResourceSnapshot, String> = Err("Web Scene 写会话尚未接入".into());
        match loaded {
            Ok(snapshot) => {
                self.snapshot = Some(snapshot);
                self.snapshot_error = None;
                Ok(())
            }
            Err(error) => {
                self.snapshot_error = Some(error.clone());
                Err(error)
            }
        }
    }

    pub fn handle(&mut self, action: ProjectExplorerAction) -> ProjectControllerOutcome {
        #[cfg(not(target_arch = "wasm32"))]
        let selected_key = match &action {
            ProjectExplorerAction::Select { key }
            | ProjectExplorerAction::OpenPreview { key }
            | ProjectExplorerAction::OpenPinned { key } => Some(key.clone()),
            _ => None,
        };
        #[cfg(not(target_arch = "wasm32"))]
        let refresh = matches!(action, ProjectExplorerAction::Refresh);
        let result = self.explorer.handle(action);
        #[cfg(not(target_arch = "wasm32"))]
        let result = {
            let mut result = result;
            if let Some(key) = selected_key.as_deref() {
                match self.select_asset_key(key) {
                    Ok(()) => result.model_changed = true,
                    Err(error) => {
                        result.status = error;
                        return result;
                    }
                }
            }
            if result.model_changed || refresh {
                if let Err(error) = self.refresh_scene_snapshot() {
                    result.status = format!("{} · 预览未更新：{error}", result.status);
                }
            }
            result
        };
        result
    }

    pub fn scene_status(&self) -> String {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut status = if let Some((session, asset)) = self.scene_asset() {
                match session.read_domain_document(asset).and_then(|copy| {
                    scene_editor::SceneProjectAdapter::new()
                        .decode(&copy.bytes)
                        .map(|scene| (copy, scene))
                        .map_err(|e| {
                            cell_project::ProjectSessionPortError::new(
                                cell_project::ProjectSessionErrorCode::InvalidRequest,
                                "Scene status",
                                e.to_string(),
                            )
                        })
                }) {
                    Ok((copy, scene)) => {
                        let prefabs = scene
                            .entities
                            .values()
                            .filter(|entity| entity.prefab_source.is_some())
                            .count();
                        let selected = self
                            .selected_entity
                            .and_then(|id| scene.entities.get(&id))
                            .map_or_else(
                                || "未选实体".into(),
                                |entity| format!("选中 {} ({})", entity.name, entity.id),
                            );
                        format!(
                            "Scene {asset} · Revision {} · {} 实体 · {} 组件 · {} Prefab 实例 · {} · {selected}",
                            copy.revision,
                            scene.entities.len(),
                            scene.components.len(),
                            prefabs,
                            if copy.dirty { "未保存" } else { "已保存" }
                        )
                    }
                    Err(error) => error.to_string(),
                }
            } else {
                "未选择 Scene；请选择项目中的 Scene 资源".into()
            };
            if let Some(prefab) = self.selected_prefab {
                status.push_str(&format!(" · Prefab {prefab}"));
            }
            if let Some(error) = &self.snapshot_error {
                status.push_str(&format!(" · 预览过期：{error}"));
                if let Some(snapshot) = &self.snapshot {
                    status.push_str(&format!("（保留 Scene {}）", snapshot.scene_asset));
                }
            }
            status
        }
        #[cfg(target_arch = "wasm32")]
        "Web Scene 写会话尚未接入".into()
    }

    pub fn execute_scene_demo(&mut self, command: &str) -> ProjectControllerOutcome {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.execute_scene_demo_desktop(command)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = command;
            outcome("Web Scene 写会话尚未接入")
        }
    }

    /// This native increment performs synchronous bounded conversion through the same session's
    /// trusted staging and publication ports. It selects the new Prefab without placing it.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn import_glb(&mut self, bytes: Vec<u8>, source_name: String) -> ProjectControllerOutcome {
        self.import_glb_desktop(bytes, source_name)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn validate_selections(&mut self) -> Result<(), String> {
        let Some(session) = self.explorer.session.clone() else {
            self.scene_asset = None;
            self.selected_entity = None;
            self.selected_prefab = None;
            return Err("未打开项目".into());
        };
        let catalog = session.current_catalog();
        if self.selected_prefab.is_some_and(|id| {
            catalog
                .assets
                .get(&id)
                .is_none_or(|asset| asset.kind != AssetKind::Prefab)
        }) {
            self.selected_prefab = None;
        }
        if self.scene_asset.is_some_and(|id| {
            catalog
                .assets
                .get(&id)
                .is_none_or(|asset| asset.kind != AssetKind::Scene)
        }) {
            self.scene_asset = None;
            self.selected_entity = None;
        }
        if self.scene_asset.is_none() && self.auto_select_scene {
            let mut scenes = catalog
                .assets
                .values()
                .filter(|asset| asset.kind == AssetKind::Scene);
            if let (Some(scene), None) = (scenes.next(), scenes.next()) {
                self.scene_asset = Some(scene.id);
                self.auto_select_scene = false;
            }
        }
        if let Some(asset) = self.scene_asset {
            let copy = session
                .read_domain_document(asset)
                .map_err(|error| error.to_string())?;
            let scene = scene_editor::SceneProjectAdapter::new()
                .decode(&copy.bytes)
                .map_err(|error| error.to_string())?;
            if self
                .selected_entity
                .is_some_and(|entity| !scene.entities.contains_key(&entity))
            {
                self.selected_entity = None;
            }
        }
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn select_asset_key(&mut self, key: &str) -> Result<(), String> {
        let session = self.explorer.session.as_ref().ok_or("未打开项目")?;
        let entry = session
            .current_explorer_snapshot()
            .entries
            .into_iter()
            .find(|entry| eui_project::entry_key(&entry.key) == key)
            .ok_or("选择目标已不存在，请刷新")?;
        match (entry.key, entry.kind) {
            (
                ProjectEntryRef::Asset { id },
                ProjectEntryKind::Asset {
                    asset_kind: AssetKind::Scene,
                },
            ) => {
                if self.scene_asset != Some(id) {
                    self.selected_entity = None;
                }
                self.scene_asset = Some(id);
                self.auto_select_scene = false;
                self.selected_prefab = None;
            }
            (
                ProjectEntryRef::Asset { id },
                ProjectEntryKind::Asset {
                    asset_kind: AssetKind::Prefab,
                },
            ) => self.selected_prefab = Some(id),
            _ => self.selected_prefab = None,
        }
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn execute_scene_demo_desktop(&mut self, command: &str) -> ProjectControllerOutcome {
        if command == "scene-add-renderer" {
            return outcome("请导入 GLB 并选择生成的 Prefab，再放置到 Scene");
        }
        if let Err(error) = self.validate_selections() {
            return outcome(error);
        }
        let Some((session, asset)) = self.scene_asset() else {
            return outcome("请先明确选择一个 Scene");
        };
        let copy = match session.read_domain_document(asset) {
            Ok(copy) => copy,
            Err(error) => return outcome(error.to_string()),
        };
        let scene = match scene_editor::SceneProjectAdapter::new().decode(&copy.bytes) {
            Ok(scene) => scene,
            Err(error) => return outcome(error.to_string()),
        };
        let revision = copy.revision;
        let (project_command, merge_key) = match command {
            "scene-create-entity" => (
                self.scene_semantic_command(
                    asset,
                    revision,
                    scene_editor::scene_root_ref(asset),
                    "scene.entity_create",
                    BTreeMap::from([(
                        semantic_name("scene.name"),
                        SemanticValue::Text("GameObject".into()),
                    )]),
                ),
                None,
            ),
            "scene-transform" => {
                let Some(entity) = self.selected_entity else {
                    return outcome("请先选择当前 Scene 的实体");
                };
                let Some(mut transform) = scene.transform(entity).cloned() else {
                    return outcome("选中实体已不存在");
                };
                transform.translation[0] += 1.0;
                (
                    self.scene_semantic_command(
                        asset,
                        revision,
                        scene_editor::entity_ref(asset, entity),
                        "scene.transform_set",
                        scene_transform_arguments(transform),
                    ),
                    Some(format!("scene.transform:{asset}:{entity}")),
                )
            }
            "scene-instantiate-prefab" => {
                let Some(prefab) = self.selected_prefab else {
                    return outcome("请明确选择要放置的 Prefab");
                };
                (
                    self.scene_semantic_command(
                        asset,
                        revision,
                        scene_editor::scene_root_ref(asset),
                        "scene.prefab_instantiate",
                        BTreeMap::from([
                            (
                                semantic_name("scene.prefab"),
                                SemanticValue::Text(prefab.to_string()),
                            ),
                            (
                                semantic_name("scene.name"),
                                SemanticValue::Text("Prefab Instance".into()),
                            ),
                        ]),
                    ),
                    None,
                )
            }
            "scene-delete-entity" => {
                let Some(entity) = self.selected_entity else {
                    return outcome("请先选择要删除的实体");
                };
                (
                    self.scene_semantic_command(
                        asset,
                        revision,
                        scene_editor::entity_ref(asset, entity),
                        "scene.entity_delete",
                        BTreeMap::new(),
                    ),
                    None,
                )
            }
            "scene-save" => {
                if !copy.dirty {
                    return outcome("当前 Scene 已保存");
                }
                (
                    ProjectCommand::CommitWorkingCopy {
                        asset,
                        message: "Save Scene".into(),
                    },
                    None,
                )
            }
            _ => return outcome(format!("未知 Scene 命令 {command}")),
        };
        self.execute_scene_project(project_command, command, merge_key)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn scene_semantic_command(
        &mut self,
        asset: AssetId,
        revision: u64,
        target: cell_semantics::SemanticRef,
        operation: &str,
        arguments: BTreeMap<SemanticName, SemanticValue>,
    ) -> ProjectCommand {
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: self.semantic_ids.generate::<SemanticRequestId>(),
                target,
                operation: semantic_name(operation),
                arguments,
                expected_revision: Some(revision),
                dry_run: false,
            },
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn execute_scene_project(
        &mut self,
        command: ProjectCommand,
        label: &str,
        merge_key: Option<String>,
    ) -> ProjectControllerOutcome {
        let Some(session) = self.explorer.session.clone() else {
            return outcome("未打开可写项目");
        };
        let result = match session.execute_command_with_merge(command, label, merge_key) {
            Ok(result) => result,
            Err(error) => return outcome(error.to_string()),
        };
        if result.status != ProjectCommandStatus::Applied {
            return outcome(command_error(&result, label));
        }
        if let Some(asset) = self.scene_asset {
            if let Some(entity) = created_entity(&result, asset) {
                self.selected_entity = Some(entity);
            }
        }
        self.explorer.refresh();
        let mut output = ProjectControllerOutcome {
            status: format!("{label} · Revision {}", result.revision.value()),
            model_changed: true,
            ..Default::default()
        };
        if let Err(error) = self.refresh_scene_snapshot() {
            output
                .status
                .push_str(&format!(" · 修改已完成，预览未更新：{error}"));
        }
        output
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn scene_asset(&self) -> Option<(Arc<DesktopProjectSession>, AssetId)> {
        Some((self.explorer.session.clone()?, self.scene_asset?))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn import_glb_desktop(
        &mut self,
        bytes: Vec<u8>,
        source_name: String,
    ) -> ProjectControllerOutcome {
        if let Err(error) = validate_glb_input(&bytes, &source_name) {
            return outcome(error);
        }
        let Some(session) = self.explorer.session.clone() else {
            return outcome("未打开可写项目");
        };
        let project = session.manifest().project_id;
        let import_id = self.semantic_ids.generate::<SemanticRequestId>();
        let prefix = format!("import-{}", import_id.as_raw().as_uuid().simple());
        let port = ImportPrefixPort {
            session: session.as_ref(),
            prefix,
        };
        let mut options = cell_3d_tools::ImportOptions::new(
            format!("{project}:{import_id}"),
            source_name.clone(),
        );
        options.limits.max_root_bytes = MAX_GLB_BYTES;
        options.limits.max_input_bytes = MAX_GLB_BYTES;
        options.limits.max_decoded_bytes = 128 * 1024 * 1024;
        options.limits.max_working_bytes = 128 * 1024 * 1024;
        options.limits.max_output_bytes = 128 * 1024 * 1024;
        let result: Result<AssetId, String> = pollster::block_on(async {
            let job = scene_editor::StaticGltfImport::begin(
                &port,
                options,
                session.revision(),
                OperationContext::default(),
            )
            .await
            .map_err(|e| e.to_string())?;
            let plan = job
                .prepare(
                    &port,
                    &bytes,
                    &mut NoExternalDependencies,
                    &mut self.semantic_ids,
                    ProjectEntryRef::Project { id: project },
                )
                .await
                .map_err(|e| e.to_string())?;
            let imported = &plan.preview().imported_assets;
            let mut prefabs = plan
                .preview()
                .changes
                .iter()
                .filter_map(|change| match change {
                    ProjectChange::EntryCreated { entry }
                        if entry.kind
                            == (ProjectEntryKind::Asset {
                                asset_kind: AssetKind::Prefab,
                            }) =>
                    {
                        match &entry.key {
                            ProjectEntryRef::Asset { id }
                                if imported.values().any(|identity| identity.asset == *id) =>
                            {
                                Some(*id)
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                });
            let prefab = match (prefabs.next(), prefabs.next()) {
                (Some(prefab), None) => prefab,
                _ => {
                    job.cancel(&port).await.map_err(|e| e.to_string())?;
                    return Err("导入计划没有唯一的本次 Prefab 身份".into());
                }
            };
            let applied =
                cell_project::ProjectSessionCommandPort::apply_prepared(session.as_ref(), plan)
                    .await;
            match applied {
                Ok(result) if result.status == ProjectCommandStatus::Applied => Ok(prefab),
                Ok(result) => {
                    let cleanup = job.cancel(&port).await;
                    Err(with_cleanup(command_error(&result, "导入"), cleanup))
                }
                Err(error) => {
                    let cleanup = job.cancel(&port).await;
                    Err(with_cleanup(error.to_string(), cleanup))
                }
            }
        });
        match result {
            Ok(prefab) => {
                self.selected_prefab = Some(prefab);
                self.explorer.refresh();
                let mut output = ProjectControllerOutcome {
                    status: format!("已导入 {source_name}；已选择 Prefab {prefab}，等待放置"),
                    model_changed: true,
                    ..Default::default()
                };
                if let Err(error) = self.refresh_scene_snapshot() {
                    output.status.push_str(&format!(" · 预览未更新：{error}"));
                }
                output
            }
            Err(error) => outcome(format!("GLB 导入失败：{error}")),
        }
    }
}
impl Default for ProjectController {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn semantic_name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("built-in Scene semantic name is valid")
}
#[cfg(not(target_arch = "wasm32"))]
fn command_error(result: &ProjectCommandResult, label: &str) -> String {
    result.diagnostics.first().map_or_else(
        || format!("{label}失败：{:?}", result.status),
        |value| value.message.clone(),
    )
}
#[cfg(not(target_arch = "wasm32"))]
fn created_entity(result: &ProjectCommandResult, asset: AssetId) -> Option<SceneEntityId> {
    let mut entities = result
        .diff
        .changes
        .iter()
        .filter_map(|change| match change {
            ProjectChange::Semantic {
                asset: changed,
                diff,
            } if *changed == asset => Some(diff.changes.iter()),
            _ => None,
        })
        .flatten()
        .filter_map(|change| {
            let SemanticChange::NodeAdded { node } = change else {
                return None;
            };
            if node.kind.as_str() != "scene.entity" {
                return None;
            }
            let SemanticIdentity::DocumentPath { document, path } = &node.reference.identity else {
                return None;
            };
            if *document != asset.into_raw() {
                return None;
            }
            let entity = path.as_str().strip_prefix("scene/entity/")?.parse().ok()?;
            (node.reference == scene_editor::entity_ref(asset, entity)).then_some(entity)
        });
    match (entities.next(), entities.next()) {
        (Some(entity), None) => Some(entity),
        _ => None,
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn scene_transform_arguments(transform: SceneTransform) -> BTreeMap<SemanticName, SemanticValue> {
    let values = [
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
    ];
    values
        .into_iter()
        .map(|(key, value)| (semantic_name(key), SemanticValue::Number(value)))
        .collect()
}
#[cfg(not(target_arch = "wasm32"))]
fn validate_glb_input(bytes: &[u8], name: &str) -> Result<(), String> {
    if bytes.len() as u64 > MAX_GLB_BYTES {
        return Err("GLB 超过本次 64 MiB 来源预算".into());
    }
    if name.is_empty()
        || name.len() > 255
        || name.contains(['/', '\\'])
        || name.chars().any(char::is_control)
        || !name.to_ascii_lowercase().ends_with(".glb")
    {
        return Err("来源名须是单个 .glb 文件名".into());
    }
    if bytes.len() < 12 || &bytes[..4] != b"glTF" {
        return Err("请选择有效的 GLB 文件".into());
    }
    if u32::from_le_bytes(bytes[4..8].try_into().unwrap()) != 2
        || u64::from(u32::from_le_bytes(bytes[8..12].try_into().unwrap())) != bytes.len() as u64
    {
        return Err("GLB 版本或文件长度无效".into());
    }
    Ok(())
}
#[cfg(not(target_arch = "wasm32"))]
fn with_cleanup(error: String, cleanup: Result<(), cell_3d_tools::ImportError>) -> String {
    match cleanup {
        Ok(()) => error,
        Err(cleanup) => format!("{error}；暂存清理失败：{cleanup}"),
    }
}
#[cfg(not(target_arch = "wasm32"))]
struct NoExternalDependencies;
#[cfg(not(target_arch = "wasm32"))]
impl cell_3d_tools::SourceResolver for NoExternalDependencies {
    fn resolve<'a>(
        &'a mut self,
        request: &'a cell_3d_tools::DependencyRequest,
    ) -> cell_3d_tools::ImportFuture<'a, Arc<[u8]>> {
        Box::pin(async move {
            Err(cell_3d_tools::ImportError::Resolver(format!(
                "本次仅支持自包含 GLB；拒绝外部依赖 {}",
                request.path
            )))
        })
    }
}

/// App-owned folder placement only: every staging/apply/query still belongs to `session`.
/// This port changes candidate relative paths, never candidate keys, bytes, bindings, revisions,
/// permissions or identities. Nested folders are published atomically with the complete graph.
#[cfg(not(target_arch = "wasm32"))]
struct ImportPrefixPort<'a> {
    session: &'a DesktopProjectSession,
    prefix: String,
}
#[cfg(not(target_arch = "wasm32"))]
impl ProjectSessionCommandPort for ImportPrefixPort<'_> {
    fn begin_import(
        &self,
        budget: cell_project::ImportBudget,
        revision: cell_project::ProjectRevision,
        context: OperationContext,
    ) -> cell_project::ProjectSessionFuture<'_, cell_project::ImportRun> {
        ProjectSessionCommandPort::begin_import(self.session, budget, revision, context)
    }
    fn stage_import_blob<'a>(
        &'a self,
        run: &'a cell_project::ImportRun,
        bytes: &'a [u8],
        context: OperationContext,
    ) -> cell_project::ProjectSessionFuture<'a, cell_project::StagedBlob> {
        ProjectSessionCommandPort::stage_import_blob(self.session, run, bytes, context)
    }
    fn seal_import<'a>(
        &'a self,
        run: &'a cell_project::ImportRun,
        context: OperationContext,
    ) -> cell_project::ProjectSessionFuture<'a, cell_project::SealedImport> {
        ProjectSessionCommandPort::seal_import(self.session, run, context)
    }
    fn cancel_import<'a>(
        &'a self,
        run: &'a cell_project::ImportRun,
        context: OperationContext,
    ) -> cell_project::ProjectSessionFuture<'a, ()> {
        ProjectSessionCommandPort::cancel_import(self.session, run, context)
    }
    fn prepare_import_graph(
        &self,
        seal: cell_project::SealedImport,
        mut graph: cell_project::ImportCandidateGraph,
        destination: ProjectEntryRef,
        label: String,
        revision: cell_project::ProjectRevision,
        context: OperationContext,
    ) -> cell_project::ProjectSessionFuture<'_, cell_project::ProjectPreparedCommand> {
        Box::pin(async move {
            for candidate in &mut graph.assets {
                candidate.path =
                    db::AssetPath::new(format!("{}/{}", self.prefix, candidate.path.as_str()))
                        .map_err(|error| {
                            cell_project::ProjectSessionPortError::new(
                                cell_project::ProjectSessionErrorCode::InvalidRequest,
                                "import destination",
                                error.to_string(),
                            )
                        })?;
            }
            ProjectSessionCommandPort::prepare_import_graph(
                self.session,
                seal,
                graph,
                destination,
                label,
                revision,
                context,
            )
            .await
        })
    }
    fn execute_command<'a>(
        &'a self,
        command: ProjectCommand,
        label: String,
    ) -> cell_project::ProjectSessionFuture<'a, ProjectCommandResult> {
        ProjectSessionCommandPort::execute_command(self.session, command, label)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn test_controller(saved: Option<&[u8]>) -> (std::path::PathBuf, ProjectController) {
    use cell_id::SequenceIdGenerator;
    use cell_project::ProjectAccessMode;
    use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
    use db::{AssetPath, ProjectManifest, ProjectWorkspace, ResourceRepository};
    let root = std::env::temp_dir().join(format!(
        "cell-arena-test-{}.cell",
        SystemIdGenerator.generate::<db::ProjectId>()
    ));
    let mut ids = SequenceIdGenerator::default();
    let workspace =
        ProjectWorkspace::create(&root, ProjectManifest::new(ids.generate(), "Arena Test"))
            .unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    let mut repository = pollster::block_on(ResourceRepository::create(
        storage,
        SequenceIdGenerator::default(),
        "Arena Test",
    ))
    .unwrap();
    let asset = pollster::block_on(repository.create_asset(
        AssetKind::Scene,
        AssetPath::new("Main.document").unwrap(),
        "Main",
    ))
    .unwrap();
    if let Some(bytes) = saved {
        pollster::block_on(repository.commit_revision(
            asset,
            bytes,
            ids.generate(),
            "Saved fixture",
            &OperationContext::default(),
        ))
        .unwrap();
    }
    let session = Arc::new(
        pollster::block_on(DesktopProjectSession::open(
            &root,
            ProjectAccessMode::Writable,
        ))
        .unwrap(),
    );
    register_test_adapters(&session);
    (
        root,
        ProjectController::from_explorer(ProjectExplorerHarness::from_session(session, None)),
    )
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn saved_only_document_reopens_and_supports_follow_up_edits() {
    let (source_root, mut source) = test_controller(None);
    assert!(
        source
            .execute_scene_demo("scene-create-entity")
            .model_changed
    );
    assert!(
        source
            .execute_scene_demo("scene-create-entity")
            .model_changed
    );
    let bytes = {
        let (session, asset) = source.scene_asset().unwrap();
        session.working_copy(asset).unwrap().bytes
    };
    let (root, mut controller) = test_controller(Some(&bytes));
    let (session, asset) = controller.scene_asset().unwrap();
    assert!(session.working_copy(asset).is_none());
    let revision = session.revision();
    let status = controller.scene_status();
    assert!(status.contains("2 实体"), "{status}");
    assert!(status.contains("已保存"), "{status}");
    assert_eq!(session.revision(), revision);
    assert!(
        session.working_copy(asset).is_none(),
        "summary must not create a draft"
    );
    drop(session);
    drop(controller);

    // A managed reader can inspect saved bytes without obtaining a writer lease or making a draft.
    let reader = DesktopProjectSession::open(&root, cell_project::ProjectAccessMode::ReadOnly);
    let reader = pollster::block_on(reader).unwrap();
    reader
        .register_domain_adapter(Arc::new(scene_editor::SceneProjectAdapter::new()))
        .unwrap();
    assert_eq!(reader.read_domain_document(asset).unwrap().bytes, bytes);
    assert!(reader.working_copy(asset).is_none());
    assert_eq!(reader.revision(), revision);
    drop(reader);

    let session = Arc::new(
        pollster::block_on(DesktopProjectSession::open(
            &root,
            cell_project::ProjectAccessMode::Writable,
        ))
        .unwrap(),
    );
    session
        .register_domain_adapter(Arc::new(scene_editor::SceneProjectAdapter::new()))
        .unwrap();
    controller = ProjectController::from_explorer(ProjectExplorerHarness::from_session(
        session.clone(),
        None,
    ));
    let entity = controller.snapshot().unwrap().scene.roots[0];
    controller.select_entity(entity).unwrap();
    let result = controller.execute_scene_demo("scene-transform");
    assert!(result.model_changed, "{}", result.status);
    let draft = session.read_domain_document(asset).unwrap();
    assert!(draft.dirty);
    assert_eq!(draft.revision, 1);
    assert_ne!(draft.bytes, bytes);
    assert!(controller.scene_status().contains("2 实体"));
    assert!(controller.scene_status().contains("未保存"));
    assert!(controller.handle(ProjectExplorerAction::Undo).model_changed);
    assert_eq!(session.read_domain_document(asset).unwrap().bytes, bytes);
    assert!(session.working_copy(asset).is_none());
    drop(session);
    drop(controller);
    drop(source);
    std::fs::remove_dir_all(root).unwrap();
    std::fs::remove_dir_all(source_root).unwrap();
}

#[cfg(all(test, not(target_arch = "wasm32")))]
fn register_test_adapters(session: &DesktopProjectSession) {
    for adapter in [
        Arc::new(scene_editor::SceneProjectAdapter::new())
            as Arc<dyn cell_project::ProjectDomainAdapter>,
        Arc::new(scene_editor::PrefabProjectAdapter::new()),
        Arc::new(scene_editor::ThreeDResourceAdapter::new()),
        Arc::new(scene_editor::ImportRecordAdapter::new()),
    ] {
        session.register_domain_adapter(adapter).unwrap();
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) mod controller_tests {
    use super::*;
    use cell_3d::{document::SceneDocument, import_record::ImportRecord};
    use std::collections::BTreeSet;

    fn document(session: &DesktopProjectSession, asset: AssetId) -> SceneDocument {
        scene_editor::SceneProjectAdapter::new()
            .decode(&session.read_domain_document(asset).unwrap().bytes)
            .unwrap()
    }
    fn select(controller: &mut ProjectController, asset: AssetId) {
        let result = controller.handle(ProjectExplorerAction::Select {
            key: asset.to_string(),
        });
        assert!(result.model_changed, "{}", result.status);
    }
    fn command(controller: &mut ProjectController, command: &str) {
        let result = controller.execute_scene_demo(command);
        assert!(result.model_changed, "{}", result.status);
    }
    fn execute(session: &DesktopProjectSession, command: ProjectCommand) -> ProjectCommandResult {
        let result = session.execute_command(command, "test").unwrap();
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.diagnostics
        );
        result
    }
    pub(crate) fn triangle_glb(external: bool) -> Vec<u8> {
        let mut json = serde_json::json!({
            "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}],
            "nodes":[{"mesh":0}], "meshes":[{"primitives":[{"attributes":{"POSITION":0},"material":0}]}],
            "materials":[{"name":"Copper","pbrMetallicRoughness":{"baseColorFactor":[0.8,0.4,0.2,1.0]}}],
            "buffers":[{"byteLength":36}], "bufferViews":[{"buffer":0,"byteLength":36}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}]
        });
        if external {
            json["buffers"][0]["uri"] = "outside.bin".into();
        }
        let mut json = serde_json::to_vec(&json).unwrap();
        while json.len() % 4 != 0 {
            json.push(b' ');
        }
        let bin: Vec<u8> = [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        let length = 12 + 8 + json.len() + if external { 0 } else { 8 + bin.len() };
        let mut output = Vec::new();
        output.extend(b"glTF");
        output.extend(2_u32.to_le_bytes());
        output.extend((length as u32).to_le_bytes());
        output.extend((json.len() as u32).to_le_bytes());
        output.extend(0x4E4F534A_u32.to_le_bytes());
        output.extend(json);
        if !external {
            output.extend((bin.len() as u32).to_le_bytes());
            output.extend(0x004E4942_u32.to_le_bytes());
            output.extend(bin);
        }
        output
    }

    #[test]
    fn multiple_scenes_require_explicit_selection_and_deletion_never_switches_targets() {
        let (root, initial) = test_controller(None);
        let session = initial.explorer.session.as_ref().unwrap().clone();
        let first = initial.scene_asset_id().unwrap();
        execute(
            &session,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: "Second.scene".into(),
                kind: AssetKind::Scene,
            },
        );
        let second = session
            .current_catalog()
            .asset_by_path(&db::AssetPath::new("Second.scene").unwrap())
            .unwrap()
            .id;
        let mut controller = ProjectController::from_explorer(
            ProjectExplorerHarness::from_session(session.clone(), None),
        );
        assert_eq!(controller.scene_asset_id(), None);
        assert!(controller.snapshot().is_none());
        let revision = session.revision();
        assert!(
            !controller
                .execute_scene_demo("scene-create-entity")
                .model_changed
        );
        assert_eq!(session.revision(), revision);
        select(&mut controller, second);
        assert_eq!(controller.scene_asset_id(), Some(second));
        command(&mut controller, "scene-create-entity");
        let entity = controller.selected_entity().unwrap();
        assert!(document(&session, second).entities.contains_key(&entity));
        assert!(document(&session, first).entities.is_empty());
        assert!(controller.handle(ProjectExplorerAction::Undo).model_changed);
        assert_eq!(controller.selected_entity(), None);
        assert!(document(&session, second).entities.is_empty());
        let removed = controller.handle(ProjectExplorerAction::DeleteConfirmed {
            key: second.to_string(),
        });
        assert!(removed.model_changed, "{}", removed.status);
        assert_eq!(controller.scene_asset_id(), None);
        assert_eq!(controller.selected_entity(), None);
        assert!(controller.snapshot_error().is_some());
        assert!(session.current_catalog().assets.contains_key(&first));
        assert!(
            !controller
                .execute_scene_demo("scene-create-entity")
                .model_changed
        );
        assert!(document(&session, first).entities.is_empty());
        assert!(controller.handle(ProjectExplorerAction::Undo).model_changed);
        assert_eq!(
            controller.scene_asset_id(),
            None,
            "undo does not silently reactivate a removed selection"
        );
        drop(controller);
        drop(initial);
        drop(session);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn selected_entity_translation_preserves_other_trs_and_rejects_invalid_edits() {
        let (root, mut controller) = test_controller(None);
        let (session, asset) = controller.scene_asset().unwrap();
        command(&mut controller, "scene-create-entity");
        let first = controller.selected_entity().unwrap();
        command(&mut controller, "scene-create-entity");
        let last = controller.selected_entity().unwrap();
        let authored = SceneTransform {
            translation: [2., 3., 4.],
            rotation: [0., 0., 1., 0.],
            scale: [-2., 3., 4.],
        };
        let copy = session.read_domain_document(asset).unwrap();
        let set = controller.scene_semantic_command(
            asset,
            copy.revision,
            scene_editor::entity_ref(asset, first),
            "scene.transform_set",
            scene_transform_arguments(authored.clone()),
        );
        execute(&session, set);
        controller.refresh_scene_snapshot().unwrap();
        controller.select_entity(first).unwrap();
        command(&mut controller, "scene-transform");
        let current = document(&session, asset);
        let mut expected = authored.clone();
        expected.translation[0] += 1.;
        assert_eq!(current.transform(first), Some(&expected));
        assert_eq!(current.transform(last), Some(&SceneTransform::default()));
        let result = controller.set_translation_axis(1, 9.);
        assert!(result.model_changed, "{}", result.status);
        expected.translation[1] = 9.;
        assert_eq!(document(&session, asset).transform(first), Some(&expected));
        let revision = session.revision();
        assert!(!controller.set_translation_axis(3, 8.).model_changed);
        assert!(!controller.set_translation_axis(0, f64::NAN).model_changed);
        assert_eq!(session.revision(), revision);
        assert!(controller.handle(ProjectExplorerAction::Undo).model_changed);
        expected.translation[1] = 3.;
        assert_eq!(document(&session, asset).transform(first), Some(&expected));
        command(&mut controller, "scene-delete-entity");
        assert_eq!(controller.selected_entity(), None);
        assert!(document(&session, asset).entities.contains_key(&last));
        assert!(!document(&session, asset).entities.contains_key(&first));
        drop(controller);
        drop(session);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn repeated_same_name_glb_imports_select_their_own_prefab_and_reopen_the_placed_scene() {
        let (root, mut controller) = test_controller(None);
        let (session, scene_asset) = controller.scene_asset().unwrap();
        let first = controller.import_glb(triangle_glb(false), "triangle.glb".into());
        assert!(first.model_changed, "{}", first.status);
        let first_prefab = controller.selected_prefab().unwrap();
        assert!(
            controller.snapshot_error().is_none(),
            "{:?}",
            controller.snapshot_error()
        );
        assert!(
            document(&session, scene_asset).entities.is_empty(),
            "import must not place the prefab"
        );
        let second = controller.import_glb(triangle_glb(false), "triangle.glb".into());
        assert!(second.model_changed, "{}", second.status);
        let second_prefab = controller.selected_prefab().unwrap();
        assert_ne!(first_prefab, second_prefab);
        let catalog = session.current_catalog();
        let prefab_ids: BTreeSet<_> = catalog
            .assets
            .values()
            .filter(|asset| asset.kind == AssetKind::Prefab)
            .map(|asset| asset.id)
            .collect();
        assert_eq!(prefab_ids, BTreeSet::from([first_prefab, second_prefab]));
        let mut namespaces = BTreeSet::new();
        for asset in catalog.assets.values().filter(|asset| {
            asset.kind == AssetKind::Custom(cell_3d::import_record::IMPORT_RECORD_KIND.into())
        }) {
            let bytes = session.read_domain_document(asset.id).unwrap().bytes;
            let record = ImportRecord::decode(&bytes).unwrap();
            for locator in record.recipe.sidecar {
                namespaces.insert(locator.source.project_namespace);
            }
        }
        assert_eq!(
            namespaces.len(),
            2,
            "same source name is a distinct import, not implicit reimport"
        );
        let model = catalog
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Model)
            .unwrap()
            .id;
        select(&mut controller, model);
        assert_eq!(
            controller.selected_prefab(),
            None,
            "Model selection must not infer any Prefab"
        );
        assert!(
            !controller
                .execute_scene_demo("scene-instantiate-prefab")
                .model_changed
        );
        select(&mut controller, second_prefab);
        command(&mut controller, "scene-instantiate-prefab");
        let placed = controller.selected_entity().unwrap();
        let scene = document(&session, scene_asset);
        assert_eq!(
            scene.entities[&placed]
                .prefab_source
                .as_ref()
                .unwrap()
                .prefab,
            second_prefab
        );
        assert_eq!(scene.entities.len(), 1);
        assert_eq!(controller.snapshot().unwrap().projection.draws.len(), 1);
        assert!(
            !controller
                .execute_scene_demo("scene-add-renderer")
                .model_changed
        );
        command(&mut controller, "scene-save");
        let saved = session.read_domain_document(scene_asset).unwrap();
        assert!(!saved.dirty);
        let old_projection = controller.snapshot().unwrap().projection.clone();
        drop(controller);
        drop(session);
        let reopened = Arc::new(
            pollster::block_on(DesktopProjectSession::open(
                &root,
                cell_project::ProjectAccessMode::Writable,
            ))
            .unwrap(),
        );
        register_test_adapters(&reopened);
        let controller = ProjectController::from_explorer(ProjectExplorerHarness::from_session(
            reopened.clone(),
            None,
        ));
        assert_eq!(controller.scene_asset_id(), Some(scene_asset));
        assert_eq!(controller.snapshot().unwrap().projection, old_projection);
        assert_eq!(
            reopened.read_domain_document(scene_asset).unwrap().bytes,
            saved.bytes
        );
        assert!(controller.snapshot_error().is_none());
        drop(controller);
        drop(reopened);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_glb_import_has_no_assets_folders_history_or_selection_side_effects() {
        let (root, mut controller) = test_controller(None);
        let (session, _) = controller.scene_asset().unwrap();
        let before = session.current_explorer_snapshot();
        let revision = session.revision();
        let history = session.history_state();
        let snapshot = controller.snapshot().unwrap().projection.clone();
        for (bytes, name) in [
            (triangle_glb(true), "external.glb"),
            (vec![0; 12], "invalid.glb"),
            (triangle_glb(false), "../outside.glb"),
        ] {
            let output = controller.import_glb(bytes, name.into());
            assert!(!output.model_changed, "{}", output.status);
            assert_eq!(session.revision(), revision);
            assert_eq!(session.history_state(), history);
            assert_eq!(
                session.current_explorer_snapshot(),
                before,
                "failed preparation must not publish an empty import directory"
            );
            assert_eq!(controller.selected_prefab(), None);
            assert_eq!(controller.snapshot().unwrap().projection, snapshot);
        }
        drop(controller);
        drop(session);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejected_snapshot_refresh_retains_last_successful_image_input_and_reports_stale() {
        let (root, mut controller) = test_controller(None);
        let (session, asset) = controller.scene_asset().unwrap();
        command(&mut controller, "scene-create-entity");
        let accepted = controller.snapshot().unwrap().projection.clone();
        let accepted_revision = controller.snapshot().unwrap().author_revision;
        let entity = controller.selected_entity().unwrap();
        // A legal author component outside the static rendering profile leaves the author edit
        // successful while the host explicitly retains its previous immutable render input.
        let result = controller.import_glb(triangle_glb(false), "triangle.glb".into());
        assert!(result.model_changed, "{}", result.status);
        let model = session
            .current_catalog()
            .assets
            .values()
            .find(|record| record.kind == AssetKind::Model)
            .unwrap()
            .id;
        let copy = session.read_domain_document(asset).unwrap();
        let request = controller.scene_semantic_command(
            asset,
            copy.revision,
            scene_editor::entity_ref(asset, entity),
            "scene.component_add",
            BTreeMap::from([
                (
                    semantic_name("scene.component_kind"),
                    SemanticValue::Text("skinned_mesh_renderer".into()),
                ),
                (
                    semantic_name("scene.model"),
                    SemanticValue::Text(model.to_string()),
                ),
            ]),
        );
        let result =
            controller.execute_scene_project(request, "unsupported preview author edit", None);
        assert!(result.model_changed);
        assert!(controller.snapshot_error().is_some());
        assert_eq!(controller.snapshot().unwrap().projection, accepted);
        assert_eq!(
            controller.snapshot().unwrap().author_revision,
            accepted_revision
        );
        assert!(controller.scene_status().contains("预览过期"));
        assert!(controller.handle(ProjectExplorerAction::Undo).model_changed);
        assert!(controller.snapshot_error().is_none());
        drop(controller);
        drop(session);
        std::fs::remove_dir_all(root).unwrap();
    }
}
