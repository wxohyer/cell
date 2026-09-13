//! Authorized, disposable mesh/animation and Gaussian reads for one active document.
use super::*;
use cell_3d::{
    animation::AnimationAsset,
    asset::{AssetData, AssetDocument},
    gaussian::GaussianCloud,
    import_record::{IMPORT_RECORD_KIND, ImportRecord},
    projection::{ProjectionLimits, ResourceVersion},
};
use cell_3d_tools::gaussian::{GaussianDecodeLimits, GaussianFormat, decode_gaussian};
use cell_project::ProjectRevision;
use scene_editor::AssetResourceSnapshot;
use std::collections::BTreeSet;

const DESCRIPTOR_BYTES: u64 = 8 * 1024 * 1024;
const SOURCE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ANIMATIONS: usize = 128;
const MAX_IMPORT_RECORDS: usize = 32;

#[derive(Clone, Debug)]
pub struct ModelPreviewAnimation {
    pub version: ResourceVersion,
    pub clip: Arc<AnimationAsset>,
}

#[derive(Clone, Debug)]
pub enum ModelPreviewData {
    Mesh {
        snapshot: Arc<AssetResourceSnapshot>,
        animations: Vec<ModelPreviewAnimation>,
    },
    Gaussian(Arc<GaussianCloud>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PreviewKey {
    project: ProjectId,
    project_revision: ProjectRevision,
    generation: u64,
    model: ResourceVersion,
}
struct PreviewEvent {
    key: PreviewKey,
    result: Result<Arc<ModelPreviewData>, String>,
}
pub(super) struct ModelPreviewState {
    tasks: ProjectTaskHost<PreviewEvent>,
    pending: Option<PreviewKey>,
    wanted: Option<AssetId>,
    key: Option<PreviewKey>,
    data: Option<Arc<ModelPreviewData>>,
    error: Option<String>,
    generation: u64,
}
impl Default for ModelPreviewState {
    fn default() -> Self {
        Self {
            tasks: ProjectTaskHost::new(),
            pending: None,
            wanted: None,
            key: None,
            data: None,
            error: None,
            generation: 0,
        }
    }
}
impl ModelPreviewState {
    pub(super) fn reset(&mut self) {
        // Keep in-flight receipts alive until consumed, including across project changes.
        self.generation = self
            .generation
            .checked_add(1)
            .expect("model preview generation exhausted");
        self.wanted = None;
        self.key = None;
        self.data = None;
        self.error = None;
    }
    pub(super) fn is_pending(&self) -> bool {
        self.tasks.is_pending()
            || self.pending.is_some()
            || (self.key.is_some() && self.data.is_none() && self.error.is_none())
    }
    fn accepts(&self, key: PreviewKey) -> bool {
        self.key == Some(key)
            && self.wanted == Some(key.model.asset)
            && self.generation == key.generation
    }
}
impl ProjectController {
    pub fn clear_model_preview(&mut self) {
        if self.model_previews.wanted.is_some() {
            self.model_previews.reset();
        }
    }
    pub(super) fn forget_model_preview(&mut self, asset: AssetId) {
        if self.model_previews.wanted == Some(asset) {
            self.model_previews.reset();
        }
    }
    pub fn request_model_preview(&mut self, asset: AssetId) -> bool {
        let unchanged = self.model_previews.wanted == Some(asset)
            && (self.model_previews.key.is_some_and(|key| {
                self.current_project_id() == Some(key.project)
                    && self.document_revision == Some(key.project_revision)
            }) || (self.model_previews.key.is_none() && self.model_previews.error.is_some()));
        if unchanged {
            return false;
        }
        if self.model_previews.wanted != Some(asset) {
            self.model_previews.reset();
            self.model_previews.wanted = Some(asset);
        }
        self.refresh_model_preview();
        self.start_model_preview();
        true
    }
    pub fn retry_model_preview(&mut self, asset: AssetId) -> bool {
        if self.model_previews.wanted != Some(asset) {
            return self.request_model_preview(asset);
        }
        self.model_previews.error = None;
        self.model_previews.data = None;
        self.refresh_model_preview();
        self.start_model_preview()
    }
    pub fn model_preview_data(&self, asset: AssetId) -> Option<Arc<ModelPreviewData>> {
        let key = self.model_previews.key?;
        (key.model.asset == asset
            && self.current_project_id() == Some(key.project)
            && self.document_revision == Some(key.project_revision))
        .then(|| self.model_previews.data.clone())
        .flatten()
    }
    pub fn model_preview_error(&self, asset: AssetId) -> Option<&str> {
        (self.model_previews.wanted == Some(asset))
            .then(|| self.model_previews.error.as_deref())
            .flatten()
    }
    /// Raw source import shares the exact Project Command used by headless clients. Format
    /// parsing is performed by the preview reader, so malformed sources remain inspectable.
    pub fn import_gaussian_file(
        &mut self,
        project: ProjectId,
        destination: ProjectEntryRef,
        name: String,
        bytes: Vec<u8>,
    ) -> ProjectControllerOutcome {
        if self.current_project_id() != Some(project) {
            return outcome("项目已改变，未导入高斯模型");
        }
        if !self.can_modify_project() {
            return outcome("当前项目不可导入高斯模型");
        }
        if crate::editor_registry::gaussian_extension(&name).is_none()
            || bytes.len() as u64 > SOURCE_BYTES
        {
            return outcome("请选择不超过 128 MiB 的 .ply 或 .splat 文件");
        }
        let target = browser_entry(PROJECT_BROWSER_SOURCE_ID, entry_key(&destination));
        let current = match self.resolve_destination(Some(&target)) {
            Ok(value) => value,
            Err(error) => return error,
        };
        if current != destination {
            return outcome("目标目录已改变，未导入高斯模型");
        }
        self.execute(
            ProjectCommand::ImportFiles {
                destination: current,
                files: vec![ProjectImportFile { name, bytes }],
            },
            "导入高斯模型",
            CommandCompletionEffects::default(),
        )
    }
    fn model_preview_key(&self, id: AssetId) -> Result<PreviewKey, String> {
        let session = self.session.as_ref().ok_or("未打开项目")?;
        let snapshot = session
            .current_explorer_snapshot()
            .map_err(|e| e.provider_message().to_owned())?;
        let catalog = session
            .current_catalog()
            .map_err(|e| e.provider_message().to_owned())?;
        let latest = session
            .current_explorer_snapshot()
            .map_err(|e| e.provider_message().to_owned())?;
        let project = session.manifest().project_id;
        if catalog.project_id != project
            || snapshot.project_id != project
            || latest.project_id != project
            || latest.generation != snapshot.generation
        {
            return Err("项目已改变，请重试模型预览".into());
        }
        let asset = catalog.assets.get(&id).ok_or("模型资源已不存在")?;
        if asset.id != id
            || self
                .editor_registry
                .route_asset(&asset.kind, asset.path.as_str())
                .kind
                != EditorKind::Model
        {
            return Err("预览资源不是模型或高斯来源".into());
        }
        let revision = asset.current_revision.ok_or("模型资源没有已保存版本")?;
        if catalog
            .revisions
            .get(&revision)
            .is_none_or(|record| record.asset_id != id)
        {
            return Err("模型资源版本身份不匹配".into());
        }
        Ok(PreviewKey {
            project,
            project_revision: ProjectRevision::new(snapshot.generation),
            generation: self.model_previews.generation,
            model: ResourceVersion {
                asset: id,
                revision,
            },
        })
    }
    pub(super) fn refresh_model_preview(&mut self) {
        let Some(asset) = self.model_previews.wanted else {
            return;
        };
        if self.has_pending_operation() {
            return;
        }
        match self.model_preview_key(asset) {
            Ok(key) => {
                if self.model_previews.key != Some(key) {
                    self.model_previews.key = Some(key);
                    self.model_previews.data = None;
                    self.model_previews.error = None;
                }
            }
            Err(error) => {
                self.model_previews.key = None;
                self.model_previews.data = None;
                self.model_previews.error = Some(error.chars().take(512).collect());
            }
        }
    }
    fn start_model_preview(&mut self) -> bool {
        if self.has_pending_operation()
            || self.model_previews.pending.is_some()
            || self.model_previews.tasks.is_pending()
            || self.model_previews.data.is_some()
            || self.model_previews.error.is_some()
        {
            return false;
        }
        let Some(key) = self.model_previews.key else {
            return false;
        };
        let Some(session) = self.session.clone() else {
            return false;
        };
        self.model_previews.pending = Some(key);
        match self.model_previews.tasks.dispatch(move || async move {
            PreviewEvent {
                key,
                result: load_preview(session, key).await,
            }
        }) {
            Ok(ProjectTaskDispatch::Pending) => true,
            result => {
                self.model_previews.pending = None;
                self.model_previews.error = Some(match result {
                    Err(error) => format!("模型预览任务未启动：{error}"),
                    _ => "模型预览读取忙碌，请重试".into(),
                });
                false
            }
        }
    }
    pub(super) fn poll_model_preview(&mut self) -> Option<ProjectControllerOutcome> {
        if let Some(event) = self.model_previews.tasks.poll() {
            let pending = self.model_previews.pending.take();
            self.refresh_model_preview();
            match event {
                Ok(event)
                    if pending == Some(event.key) && self.model_previews.accepts(event.key) =>
                {
                    match event.result {
                        Ok(data) => self.model_previews.data = Some(data),
                        Err(error) => {
                            self.model_previews.error = Some(error.chars().take(512).collect())
                        }
                    }
                }
                Err(error) if pending.is_some_and(|key| self.model_previews.accepts(key)) => {
                    self.model_previews.error = Some(format!("模型预览读取失败：{error}"))
                }
                _ => {}
            }
            self.start_model_preview();
            return Some(outcome("模型预览状态已更新"));
        }
        self.start_model_preview();
        None
    }
}

async fn read_header(
    session: &ProjectSessionHandle,
    key: PreviewKey,
    catalog: &db::ResourceCatalog,
    version: ResourceVersion,
    budget: &mut u64,
) -> Result<Vec<u8>, String> {
    let record = catalog
        .revisions
        .get(&version.revision)
        .filter(|record| record.asset_id == version.asset)
        .ok_or("资源版本身份不匹配")?;
    let reference = record
        .blobs
        .iter()
        .find(|blob| blob.role == "content")
        .ok_or("资源没有内容块")?;
    if reference.len > *budget {
        return Err("模型预览来源超过读取预算".into());
    }
    let result = session
        .read_resource_blob(
            ProjectResourceBlobRequest {
                project: key.project,
                asset: version.asset,
                revision: version.revision,
                role: "content".into(),
                max_bytes: *budget,
                expected_project_revision: Some(key.project_revision),
            },
            OperationContext::default().with_budget(*budget),
        )
        .await
        .map_err(|e| e.provider_message().to_owned())?;
    if result.project != key.project
        || result.project_revision != key.project_revision
        || result.asset != version.asset
        || result.revision != version.revision
        || result.role != reference.role
        || result.blob != reference.blob
        || result.bytes.len() as u64 != reference.len
        || db::BlobId::for_bytes(&result.bytes) != reference.blob
    {
        return Err("模型预览返回的身份、版本或摘要不匹配".into());
    }
    *budget -= reference.len;
    Ok(result.bytes)
}

async fn load_preview(
    session: ProjectSessionHandle,
    key: PreviewKey,
) -> Result<Arc<ModelPreviewData>, String> {
    let catalog = session
        .current_catalog()
        .map_err(|e| e.provider_message().to_owned())?;
    if catalog.project_id != key.project {
        return Err("模型项目身份不匹配".into());
    }
    let asset = catalog
        .assets
        .get(&key.model.asset)
        .ok_or("模型资源已不存在")?;
    let data = if asset.kind == AssetKind::Model {
        let snapshot = AssetResourceSnapshot::load(
            session.as_ref(),
            key.project,
            key.model,
            AssetKind::Model,
            key.project_revision,
            SceneSnapshotLimits {
                max_author_bytes: 0,
                max_descriptor_bytes: DESCRIPTOR_BYTES,
                max_resource_bytes: SOURCE_BYTES,
                max_resources: 256,
                max_blocks: 512,
                projection: ProjectionLimits {
                    max_draws: 1024,
                    ..Default::default()
                },
            },
            OperationContext::default().with_budget(DESCRIPTOR_BYTES + SOURCE_BYTES),
            None,
        )
        .await
        .map_err(|e| e.provider_message().to_owned())?;
        let animations = load_animations(&session, key, &catalog).await?;
        ModelPreviewData::Mesh {
            snapshot: Arc::new(snapshot),
            animations,
        }
    } else {
        let extension = crate::editor_registry::gaussian_extension(asset.path.as_str())
            .ok_or("高斯来源扩展名不支持")?;
        let format = GaussianFormat::from_extension(extension).ok_or("高斯来源格式不支持")?;
        let mut budget = SOURCE_BYTES;
        let bytes = read_header(&session, key, &catalog, key.model, &mut budget).await?;
        ModelPreviewData::Gaussian(Arc::new(
            decode_gaussian(&bytes, format, GaussianDecodeLimits::default())
                .map_err(|e| e.to_string())?,
        ))
    };
    let latest = session
        .current_explorer_snapshot()
        .map_err(|e| e.provider_message().to_owned())?;
    if latest.project_id != key.project || latest.generation != key.project_revision.value() {
        return Err("读取期间项目已改变".into());
    }
    Ok(Arc::new(data))
}

async fn load_animations(
    session: &ProjectSessionHandle,
    key: PreviewKey,
    catalog: &db::ResourceCatalog,
) -> Result<Vec<ModelPreviewAnimation>, String> {
    // Only an exact generated baseline associates clips with a model. Paths and names are
    // never identities, and edited/new model versions must not inherit an old rig's clips.
    let mut records = BTreeSet::new();
    for edge in &catalog.dependencies {
        if edge.target == key.model.asset
            && edge.pinned_revision == Some(key.model.revision)
            && catalog
                .assets
                .get(&edge.source)
                .is_some_and(|asset| asset.kind == AssetKind::Custom(IMPORT_RECORD_KIND.into()))
        {
            records.insert(edge.source);
            if records.len() > MAX_IMPORT_RECORDS {
                return Err("模型关联导入记录超过预览预算".into());
            }
        }
    }
    let mut budget = DESCRIPTOR_BYTES;
    let mut versions = BTreeSet::new();
    for id in records {
        let revision = catalog
            .assets
            .get(&id)
            .and_then(|asset| asset.current_revision)
            .ok_or("导入记录没有版本")?;
        let bytes = read_header(
            session,
            key,
            catalog,
            ResourceVersion {
                asset: id,
                revision,
            },
            &mut budget,
        )
        .await?;
        let record = ImportRecord::decode(&bytes).map_err(|e| e.to_string())?;
        if !record.source_map.mappings.iter().any(|mapping| {
            mapping.target.asset == key.model.asset
                && mapping.target.baseline_revision == Some(key.model.revision)
        }) {
            continue;
        }
        for mapping in record.source_map.mappings {
            let target = mapping.target;
            if catalog
                .assets
                .get(&target.asset)
                .is_some_and(|asset| asset.kind == AssetKind::Animation)
            {
                let revision = target.baseline_revision.ok_or("动画来源没有精确版本")?;
                versions.insert(ResourceVersion {
                    asset: target.asset,
                    revision,
                });
                if versions.len() > MAX_ANIMATIONS {
                    return Err("模型动画数量超过预览预算".into());
                }
            }
        }
    }
    let mut result = Vec::new();
    for version in versions {
        let bytes = read_header(session, key, catalog, version, &mut budget).await?;
        let document = AssetDocument::decode(&bytes).map_err(|e| e.to_string())?;
        document.validate().map_err(|e| e.to_string())?;
        let AssetData::Animation(clip) = document.data else {
            return Err("动画来源资源类型不匹配".into());
        };
        result.push(ModelPreviewAnimation {
            version,
            clip: Arc::new(clip),
        });
    }
    Ok(result)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::super::tests::{controller_fixture, drain_scene_tasks};
    use super::*;

    fn splat() -> Vec<u8> {
        let mut bytes = Vec::new();
        for value in [0_f32, 0., 0., 0.1, 0.2, 0.3] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend([220, 100, 40, 255, 255, 128, 128, 128]);
        bytes
    }
    fn import_splat(controller: &mut ProjectController, name: &str, gui: bool) -> AssetId {
        let project = controller.current_project_id().unwrap();
        let destination = ProjectEntryRef::Project { id: project };
        let initial = if gui {
            controller.import_gaussian_file(project, destination, name.into(), splat())
        } else {
            controller.execute(
                ProjectCommand::ImportFiles {
                    destination,
                    files: vec![ProjectImportFile {
                        name: name.into(),
                        bytes: splat(),
                    }],
                },
                "headless Gaussian import",
                CommandCompletionEffects::default(),
            )
        };
        assert!(
            drain_scene_tasks(controller, initial)
                .iter()
                .all(|result| result.error_code.is_none())
        );
        let catalog = controller.current_catalog().unwrap();
        let asset = catalog
            .assets
            .values()
            .find(|asset| asset.display_name == name)
            .unwrap();
        assert_eq!(asset.kind, AssetKind::Custom("gaussian-splat".into()));
        asset.id
    }
    fn wait_preview(controller: &mut ProjectController, asset: AssetId) -> Arc<ModelPreviewData> {
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        loop {
            controller.poll_async();
            assert!(
                controller.model_preview_error(asset).is_none(),
                "{:?}",
                controller.model_preview_error(asset)
            );
            if let Some(data) = controller.model_preview_data(asset) {
                return data;
            }
            assert!(std::time::Instant::now() < deadline, "model reader stalled");
            std::thread::yield_now();
        }
    }
    #[test]
    fn model_preview_single_click_pinned_open_and_pbr_snapshot_are_view_only() {
        let (_directory, mut controller) = controller_fixture("ModelPreviewMesh");
        let initial = controller.scene_import_glb(
            include_bytes!("../../fixtures/two-material-cube.glb").to_vec(),
            "Mesh.glb".into(),
        );
        assert!(
            drain_scene_tasks(&mut controller, initial)
                .iter()
                .all(|result| result.error_code.is_none())
        );
        let asset = controller.material_preview_models()[0].0;
        let before = controller.image_authority_for_test();
        let selected =
            controller.select_browser_asset(&browser_entry("project", asset.to_string()));
        assert!(selected.error_code.is_none());
        assert_eq!(
            controller.active_document(),
            Some((asset, EditorKind::Model))
        );
        assert!(!controller.image_document_is_pinned(asset));
        controller.request_model_preview(asset);
        let data = wait_preview(&mut controller, asset);
        let ModelPreviewData::Mesh {
            snapshot,
            animations,
        } = data.as_ref()
        else {
            panic!("mesh expected")
        };
        assert_eq!(snapshot.root.asset, asset);
        assert_eq!(snapshot.materials.len(), 2);
        assert!(animations.is_empty());
        controller.handle(
            "project",
            ProjectExplorerAction::OpenPinned {
                key: asset.to_string(),
            },
        );
        assert!(controller.image_document_is_pinned(asset));
        assert_eq!(controller.image_authority_for_test(), before);
    }
    #[test]
    fn model_preview_gaussian_gui_and_headless_import_use_same_source_and_no_view_writes() {
        let (_directory, mut controller) = controller_fixture("ModelPreviewGaussian");
        let gui = import_splat(&mut controller, "Gui.splat", true);
        let headless = import_splat(&mut controller, "Headless.splat", false);
        let before = controller.image_authority_for_test();
        for asset in [gui, headless] {
            controller.select_browser_asset(&browser_entry("project", asset.to_string()));
            assert_eq!(
                controller.active_document(),
                Some((asset, EditorKind::Model))
            );
            controller.request_model_preview(asset);
            let data = wait_preview(&mut controller, asset);
            let ModelPreviewData::Gaussian(cloud) = data.as_ref() else {
                panic!("Gaussian expected")
            };
            assert_eq!(cloud.len(), 1);
        }
        assert_eq!(controller.image_authority_for_test(), before);
    }
    #[test]
    fn model_preview_loads_exact_imported_node_and_skin_animation_baselines() {
        for (name, bytes, skinned) in [
            (
                "Node",
                crate::model_preview_fixtures::animated_fixture(),
                false,
            ),
            (
                "Skin",
                crate::model_preview_fixtures::skinned_fixture(),
                true,
            ),
        ] {
            let (directory, mut controller) = controller_fixture(&format!("ModelPreview{name}"));
            let before_import = controller.image_authority_for_test();
            let initial = controller.scene_import_glb(bytes.clone(), format!("{name}.glb"));
            let mut outcomes = drain_scene_tasks(&mut controller, initial);
            if skinned {
                assert!(
                    outcomes.iter().any(|result| result.error_code.is_some()
                        && result.status.contains("project domain migration")),
                    "old-epoch skin import must retain its explicit migration requirement"
                );
                assert_eq!(
                    controller.image_authority_for_test(),
                    before_import,
                    "rejected skin import must not modify author history"
                );
                // Prepare an explicitly migrated acceptance project through the same runtime
                // adapter/Project Command route as generate_s6. Production preview/import
                // never upgrades an existing user's document format implicitly.
                let root = directory.path().join(format!("ModelPreview{name}.cell"));
                drop(controller);
                let runtime = pollster::block_on(cell_project::DesktopProjectSession::open(
                    root.clone(),
                    ProjectAccessMode::Writable,
                ))
                .unwrap();
                cell_project::ProjectSessionAdapterPort::register_domain_adapter(
                    &runtime,
                    Arc::new(scene_editor::SceneProjectAdapter::new_runtime()),
                )
                .unwrap();
                let created =
                    pollster::block_on(cell_project::ProjectSessionCommandPort::execute_command(
                        &runtime,
                        ProjectCommand::CreateAsset {
                            parent: ProjectEntryRef::Project {
                                id: cell_project::ProjectSessionQueryPort::manifest(&runtime)
                                    .project_id,
                            },
                            name: "Runtime.scene".into(),
                            kind: AssetKind::Scene,
                        },
                        "Create runtime migration fixture".into(),
                    ))
                    .unwrap();
                assert_eq!(created.status, ProjectCommandStatus::Applied);
                let catalog =
                    cell_project::ProjectSessionQueryPort::current_catalog(&runtime).unwrap();
                let scene = catalog
                    .assets
                    .values()
                    .find(|asset| asset.kind == AssetKind::Scene)
                    .unwrap()
                    .id;
                let migrated =
                    pollster::block_on(cell_project::ProjectSessionCommandPort::execute_command(
                        &runtime,
                        ProjectCommand::MigrateDomains {
                            assets: vec![scene],
                        },
                        "Explicit runtime fixture migration".into(),
                    ))
                    .unwrap();
                assert_eq!(migrated.status, ProjectCommandStatus::Applied);
                drop(runtime);
                controller = ProjectController::new();
                let opened = controller
                    .apply_startup(DesktopProjectStartup::parse(Some(root.as_os_str()), None))
                    .unwrap();
                assert!(
                    drain_scene_tasks(&mut controller, opened)
                        .iter()
                        .all(|result| result.error_code.is_none())
                );
                let initial = controller.scene_import_glb(bytes, format!("{name}.glb"));
                outcomes = drain_scene_tasks(&mut controller, initial);
            }
            assert!(
                outcomes.iter().all(|result| result.error_code.is_none()),
                "{name} import outcomes: {:?}",
                outcomes
                    .iter()
                    .map(|result| (&result.status, result.error_code))
                    .collect::<Vec<_>>()
            );
            let asset = controller.material_preview_models()[0].0;
            let before = controller.image_authority_for_test();
            controller.request_model_preview(asset);
            let data = wait_preview(&mut controller, asset);
            let ModelPreviewData::Mesh {
                snapshot,
                animations,
            } = data.as_ref()
            else {
                panic!("mesh expected")
            };
            assert!(
                !animations.is_empty(),
                "imported clips must be associated through exact ImportRecord identity"
            );
            let model = snapshot.models.get(&snapshot.root).unwrap();
            assert_eq!(model.skinning.is_some(), skinned);
            for animation in animations {
                assert!(animation.clip.clip.duration > 0.);
                assert!(
                    animation
                        .clip
                        .clip
                        .tracks
                        .iter()
                        .all(|track| model.nodes.iter().any(|node| node.id == track.node))
                );
            }
            assert_eq!(controller.image_authority_for_test(), before);
        }
    }
    #[test]
    fn model_preview_close_and_model_switch_discard_old_receipt() {
        let (_directory, mut controller) = controller_fixture("ModelPreviewStale");
        let first = import_splat(&mut controller, "First.splat", true);
        let second = import_splat(&mut controller, "Second.splat", true);
        controller.request_model_preview(first);
        let key = controller.model_previews.pending.unwrap();
        controller.close_document(first);
        assert!(!controller.model_previews.accepts(key));
        controller.request_model_preview(second);
        wait_preview(&mut controller, second);
        assert!(controller.model_preview_data(first).is_none());
        assert!(controller.model_preview_error(first).is_none());
    }
    #[test]
    fn model_preview_saved_gaussian_is_available_read_only_without_import_permission() {
        let (directory, mut writer) = controller_fixture("ModelPreviewReadOnly");
        let asset = import_splat(&mut writer, "Saved.splat", true);
        let mut reader = ProjectController::new();
        let initial = reader
            .apply_startup(DesktopProjectStartup::parse(
                Some(
                    directory
                        .path()
                        .join("ModelPreviewReadOnly.cell")
                        .as_os_str(),
                ),
                Some(std::ffi::OsStr::new("read-only")),
            ))
            .unwrap();
        assert!(
            drain_scene_tasks(&mut reader, initial)
                .iter()
                .all(|result| result.error_code.is_none())
        );
        let before = reader.image_authority_for_test();
        reader.request_model_preview(asset);
        wait_preview(&mut reader, asset);
        assert!(!reader.has_project_write_access());
        let project = reader.current_project_id().unwrap();
        let result = reader.import_gaussian_file(
            project,
            ProjectEntryRef::Project { id: project },
            "Denied.splat".into(),
            splat(),
        );
        assert!(result.status.contains("不可导入"));
        assert_eq!(reader.image_authority_for_test(), before);
    }
    #[test]
    fn model_preview_invalid_source_has_local_error_and_no_author_changes() {
        let (_directory, mut controller) = controller_fixture("ModelPreviewInvalid");
        let project = controller.current_project_id().unwrap();
        let initial = controller.import_gaussian_file(
            project,
            ProjectEntryRef::Project { id: project },
            "Invalid.ply".into(),
            b"ply\nformat ascii 1.0\nend_header\n".to_vec(),
        );
        drain_scene_tasks(&mut controller, initial);
        let asset = controller
            .current_catalog()
            .unwrap()
            .assets
            .values()
            .find(|asset| asset.display_name == "Invalid.ply")
            .unwrap()
            .id;
        let before = controller.image_authority_for_test();
        controller.request_model_preview(asset);
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while controller.model_preview_error(asset).is_none() {
            controller.poll_async();
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(controller.model_preview_data(asset).is_none());
        assert_eq!(controller.image_authority_for_test(), before);
    }
}
