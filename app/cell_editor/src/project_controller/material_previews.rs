//! One active, disposable material preview. Reads never create author documents or history.

use super::model_previews::PreviewReadError;
use super::*;
use cell_3d::projection::{ProjectionLimits, ResourceVersion};
use cell_project::ProjectRevision;
use scene_editor::AssetResourceSnapshot;

const DESCRIPTOR_BYTES: u64 = 8 * 1024 * 1024;
const SOURCE_BYTES: u64 = 64 * 1024 * 1024;
const MODEL_OPTIONS: usize = 2048;

#[derive(Clone, Debug)]
pub struct MaterialPreviewData {
    pub material: Arc<AssetResourceSnapshot>,
    pub model: Option<Arc<AssetResourceSnapshot>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PreviewKey {
    project: ProjectId,
    project_revision: ProjectRevision,
    generation: u64,
    material: ResourceVersion,
    model: Option<ResourceVersion>,
}

struct PreviewEvent {
    key: PreviewKey,
    result: Result<Arc<MaterialPreviewData>, PreviewReadError>,
}

pub(super) struct MaterialPreviewState {
    tasks: ProjectTaskHost<PreviewEvent>,
    pending: Option<PreviewKey>,
    read: ReadTaskControl,
    wanted: Option<(AssetId, Option<AssetId>)>,
    key: Option<PreviewKey>,
    data: Option<Arc<MaterialPreviewData>>,
    error: Option<String>,
    generation: u64,
}

impl Default for MaterialPreviewState {
    fn default() -> Self {
        Self {
            tasks: ProjectTaskHost::new(),
            pending: None,
            read: ReadTaskControl::default(),
            wanted: None,
            key: None,
            data: None,
            error: None,
            generation: 0,
        }
    }
}

impl MaterialPreviewState {
    pub(super) fn cancel_read(&self) {
        self.read.cancel();
    }
    pub(super) fn worker_pending(&self) -> bool {
        self.tasks.is_pending()
    }
    pub(super) fn drain_cancelled_read(&mut self) -> bool {
        if !self.read.is_cancelled() || self.tasks.poll().is_none() {
            return false;
        }
        self.pending = None;
        self.read.finish();
        true
    }

    pub(super) fn reset(&mut self) {
        self.read.cancel();
        // Consume old in-flight receipts before starting another reader, including across
        // project switches. At most one bundle plus one bounded read can be alive here.
        self.generation = self
            .generation
            .checked_add(1)
            .expect("preview generation exhausted");
        self.wanted = None;
        self.key = None;
        self.data = None;
        self.error = None;
    }

    pub(super) fn is_pending(&self) -> bool {
        self.tasks.is_pending()
            || self.pending.is_some()
            || (self.wanted.is_some() && self.data.is_none() && self.error.is_none())
    }

    pub(super) fn read_in_flight(&self) -> bool {
        self.tasks.is_pending() || self.pending.is_some()
    }

    fn accepts(&self, key: PreviewKey) -> bool {
        self.key == Some(key)
            && self.wanted == Some((key.material.asset, key.model.map(|model| model.asset)))
            && self.generation == key.generation
    }
}

impl ProjectController {
    /// Release heavy immutable inputs when the central host leaves the material viewer.
    pub fn clear_material_preview(&mut self) {
        if self.material_previews.wanted.is_some() {
            self.material_previews.reset();
        }
    }

    /// Select the active preview's immutable inputs. Primitive choices use `model: None`.
    /// Inactive tabs retain only their lightweight view preferences in the document host.
    pub fn request_material_preview(&mut self, material: AssetId, model: Option<AssetId>) -> bool {
        let wanted = Some((material, model));
        let unchanged = self.material_previews.wanted == wanted
            && (self.material_previews.key.is_some_and(|key| {
                self.current_project_id() == Some(key.project)
                    && self.document_revision == Some(key.project_revision)
            }) || (self.material_previews.key.is_none()
                && self.material_previews.error.is_some()));
        if unchanged {
            return false;
        }
        self.material_previews.read.cancel();
        if self.material_previews.wanted != wanted {
            self.material_previews.reset();
            self.material_previews.wanted = wanted;
        }
        self.start_material_preview();
        true
    }

    pub fn retry_material_preview(&mut self, material: AssetId, model: Option<AssetId>) -> bool {
        if self.material_previews.wanted != Some((material, model)) {
            return self.request_material_preview(material, model);
        }
        self.material_previews.error = None;
        self.material_previews.data = None;
        self.start_material_preview()
    }

    pub fn material_preview_data(&self, asset: AssetId) -> Option<Arc<MaterialPreviewData>> {
        let key = self.material_previews.key?;
        (key.material.asset == asset
            && self.current_project_id() == Some(key.project)
            && self.document_revision == Some(key.project_revision))
        .then(|| self.material_previews.data.clone())
        .flatten()
    }

    pub fn material_preview_error(&self, asset: AssetId) -> Option<&str> {
        (self.material_previews.wanted.map(|(id, _)| id) == Some(asset))
            .then(|| self.material_previews.error.as_deref())
            .flatten()
    }

    /// Saved Models only; the list is authorized through the existing session Catalog.
    pub fn material_preview_models(&self) -> Vec<(AssetId, String)> {
        let Ok(catalog) = self.current_catalog() else {
            return Vec::new();
        };
        let mut result: Vec<_> = catalog
            .assets
            .values()
            .filter_map(|asset| {
                if asset.kind != AssetKind::Model || catalog.assets.get(&asset.id)?.id != asset.id {
                    return None;
                }
                let revision = asset.current_revision?;
                if catalog.revisions.get(&revision)?.asset_id != asset.id {
                    return None;
                }
                let name = if asset.display_name.trim().is_empty() {
                    asset
                        .path
                        .as_str()
                        .rsplit('/')
                        .next()
                        .unwrap_or("Model")
                        .to_owned()
                } else {
                    asset.display_name.clone()
                };
                Some((asset.id, name))
            })
            .take(MODEL_OPTIONS)
            .collect();
        result.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
        result
    }

    pub(super) fn forget_material_preview(&mut self, asset: AssetId) {
        if self.material_previews.wanted.map(|(id, _)| id) == Some(asset) {
            self.material_previews.reset();
        }
    }

    fn material_preview_key(
        &self,
        material: AssetId,
        model: Option<AssetId>,
    ) -> Result<PreviewKey, String> {
        let session = self.session.as_ref().ok_or("未打开项目")?;
        let snapshot = session
            .current_explorer_snapshot()
            .map_err(|e| e.provider_message().to_owned())?;
        let project = session.manifest().project_id;
        let catalog = session
            .current_catalog()
            .map_err(|e| e.provider_message().to_owned())?;
        let latest = session
            .current_explorer_snapshot()
            .map_err(|e| e.provider_message().to_owned())?;
        if catalog.project_id != project
            || snapshot.project_id != project
            || latest.project_id != project
            || latest.generation != snapshot.generation
        {
            return Err("项目已改变，请重试材质预览".into());
        }
        let version = |id, kind| {
            let asset = catalog.assets.get(&id).ok_or("预览资源已不存在")?;
            if asset.id != id || asset.kind != kind {
                return Err("预览资源类型不匹配");
            }
            let revision = asset.current_revision.ok_or("预览资源没有已保存版本")?;
            if catalog
                .revisions
                .get(&revision)
                .is_none_or(|record| record.asset_id != id)
            {
                return Err("预览资源版本身份不匹配");
            }
            Ok(ResourceVersion {
                asset: id,
                revision,
            })
        };
        Ok(PreviewKey {
            project,
            project_revision: ProjectRevision::new(snapshot.generation),
            generation: self.material_previews.generation,
            material: version(material, AssetKind::Material)?,
            model: model
                .map(|model| version(model, AssetKind::Model))
                .transpose()?,
        })
    }

    pub(super) fn refresh_material_preview(&mut self) {
        if self.material_previews.pending.is_some_and(|p| {
            Some(p.project) != self.current_project_id()
                || Some(p.project_revision) != self.document_revision
        }) {
            self.material_previews.read.cancel();
        }
        let Some((material, model)) = self.material_previews.wanted else {
            return;
        };
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Material)
            || self.material_previews.read_in_flight()
        {
            return;
        }
        match self.material_preview_key(material, model) {
            Ok(key) => {
                if self.material_previews.key != Some(key) {
                    self.material_previews.key = Some(key);
                    self.material_previews.data = None;
                    self.material_previews.error = None;
                }
            }
            Err(error) => {
                self.material_previews.key = None;
                self.material_previews.data = None;
                self.material_previews.error = Some(error.chars().take(512).collect());
            }
        }
    }

    fn start_material_preview(&mut self) -> bool {
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Material)
            || self.material_previews.pending.is_some()
            || self.material_previews.tasks.is_pending()
            || self.material_previews.data.is_some()
            || self.material_previews.error.is_some()
        {
            return false;
        }
        self.refresh_material_preview();
        let Some(key) = self.material_previews.key else {
            return false;
        };
        let Some(session) = self.session.clone() else {
            return false;
        };
        self.material_previews.pending = Some(key);
        let context = self
            .material_previews
            .read
            .begin(cell_storage::OperationPriority::Normal);
        let cache = self.resource_cache.clone();
        let dispatch = self.material_previews.tasks.dispatch(move || async move {
            let result = load_preview_with_cache(session, key, context, Some(cache)).await;
            PreviewEvent { key, result }
        });
        match dispatch {
            Ok(ProjectTaskDispatch::Pending) => true,
            result => {
                self.material_previews.pending = None;
                self.material_previews.read.finish();
                self.material_previews.error = Some(match result {
                    Err(error) => format!("材质预览任务未启动：{error}"),
                    _ => "材质预览读取忙碌，请重试".into(),
                });
                false
            }
        }
    }

    pub(super) fn poll_material_preview(&mut self) -> Option<ProjectControllerOutcome> {
        if let Some(event) = self.material_previews.tasks.poll() {
            let pending = self.material_previews.pending.take();
            if self.material_previews.read.finish() {
                self.refresh_material_preview();
                self.start_material_preview();
                return Some(outcome("已丢弃取消的材质读取回执"));
            }
            // Reauthorize the complete key before publishing an asynchronous read result.
            self.refresh_material_preview();
            match event {
                Ok(event)
                    if pending == Some(event.key) && self.material_previews.accepts(event.key) =>
                {
                    match event.result {
                        Ok(data) => self.material_previews.data = Some(data),
                        Err(PreviewReadError::Cancelled) => {}
                        Err(error) => {
                            self.material_previews.error =
                                Some(error.to_string().chars().take(512).collect())
                        }
                    }
                }
                Err(error) if pending.is_some_and(|key| self.material_previews.accepts(key)) => {
                    self.material_previews.error = Some(format!("材质预览读取失败：{error}"));
                }
                _ => {}
            }
            self.start_material_preview();
            return Some(outcome("材质预览状态已更新"));
        }
        self.start_material_preview();
        None
    }
}

#[cfg(test)]
async fn load_preview_with_context(
    session: ProjectSessionHandle,
    key: PreviewKey,
    context: OperationContext,
) -> Result<Arc<MaterialPreviewData>, PreviewReadError> {
    load_preview_with_cache(session, key, context, None).await
}

async fn load_preview_with_cache(
    session: ProjectSessionHandle,
    key: PreviewKey,
    context: OperationContext,
    cache: Option<Arc<editor_resources::resource_cache::ResourceCache>>,
) -> Result<Arc<MaterialPreviewData>, PreviewReadError> {
    super::read_tasks::checkpoint(&context)?;
    let limits = SceneSnapshotLimits {
        max_author_bytes: 0,
        max_descriptor_bytes: DESCRIPTOR_BYTES,
        max_resource_bytes: SOURCE_BYTES,
        max_resources: 128,
        max_blocks: 256,
        projection: ProjectionLimits {
            max_draws: 1024,
            ..Default::default()
        },
    };
    let read = |root, kind, demand| {
        AssetResourceSnapshot::load_with_cache(
            session.as_ref(),
            key.project,
            root,
            kind,
            key.project_revision,
            limits,
            context.clone().with_budget(DESCRIPTOR_BYTES + SOURCE_BYTES),
            None,
            demand,
            cache.clone(),
        )
    };
    let material = read(
        key.material,
        AssetKind::Material,
        cell_3d::display::ResourceDemand::FULL,
    )
    .await?;
    let model = if let Some(version) = key.model {
        Some(Arc::new(
            read(
                version,
                AssetKind::Model,
                cell_3d::display::ResourceDemand::GEOMETRY_ONLY,
            )
            .await?,
        ))
    } else {
        None
    };
    super::read_tasks::checkpoint(&context)?;
    Ok(Arc::new(MaterialPreviewData {
        material: Arc::new(material),
        model,
    }))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::super::tests::{controller_fixture, drain_scene_tasks};
    use super::*;
    use cell_3d::asset::{
        AlphaMode, CoordinateSystem, LocalId, MaterialDraft, MaterialModel, ModelAsset, ModelNode,
        ResourceDraftData, ResourceImportDraft, Transform,
    };
    use cell_project::{
        CandidateAssetKey, ImportBudget, ImportCandidateAsset, ImportCandidateGraph,
    };

    fn import_resources(controller: &mut ProjectController) -> (AssetId, AssetId) {
        let session = controller.session.clone().unwrap();
        let revision = controller.image_authority_for_test().0;
        let (material, model) = pollster::block_on(async {
            let run = session
                .begin_import(
                    ImportBudget::default(),
                    revision,
                    OperationContext::default(),
                )
                .await
                .unwrap();
            let drafts = [
                (
                    "Preview.cellmaterial",
                    AssetKind::Material,
                    ResourceDraftData::Material(MaterialDraft {
                        model: MaterialModel::Pbr {
                            base_color: [0.2, 0.5, 0.8, 1.0],
                            metallic: 0.3,
                            roughness: 0.4,
                            emissive: [0.0; 3],
                            normal_scale: 1.0,
                            occlusion_strength: 1.0,
                        },
                        alpha: AlphaMode::Opaque,
                        double_sided: false,
                        textures: Vec::new(),
                    }),
                ),
                (
                    "Preview.cellmodel",
                    AssetKind::Model,
                    ResourceDraftData::Model(ModelAsset {
                        coordinates: CoordinateSystem::RightHandedYUpMeters,
                        blocks: Vec::new(),
                        meshes: Vec::new(),
                        material_slots: Vec::new(),
                        nodes: vec![ModelNode {
                            id: LocalId::new("root").unwrap(),
                            name: "Root".into(),
                            parent: None,
                            transform: Transform::default(),
                            mesh: None,
                        }],
                        lighting: None,
                        skinning: None,
                    }),
                ),
            ];
            let graph = ImportCandidateGraph {
                assets: drafts
                    .into_iter()
                    .map(|(name, kind, draft)| ImportCandidateAsset {
                        key: CandidateAssetKey::new(name).unwrap(),
                        kind,
                        path: db::AssetPath::new(name).unwrap(),
                        display_name: name.into(),
                        tags: Default::default(),
                        document: ResourceImportDraft::new(draft).encode().unwrap(),
                        blobs: Vec::new(),
                        bindings: Default::default(),
                    })
                    .collect(),
                ..Default::default()
            };
            let seal = session
                .seal_import(&run, OperationContext::default())
                .await
                .unwrap();
            let prepared = session
                .prepare_import_graph(
                    seal,
                    graph,
                    ProjectEntryRef::Project {
                        id: session.manifest().project_id,
                    },
                    "Material preview fixtures".into(),
                    revision,
                    OperationContext::default(),
                )
                .await
                .unwrap();
            let material = prepared.preview().imported_assets
                [&CandidateAssetKey::new("Preview.cellmaterial").unwrap()]
                .asset;
            let model = prepared.preview().imported_assets
                [&CandidateAssetKey::new("Preview.cellmodel").unwrap()]
                .asset;
            let result = session.apply_prepared(prepared).await.unwrap();
            assert!(matches!(result.status, ProjectCommandStatus::Applied));
            (material, model)
        });
        controller.refresh();
        (material, model)
    }

    fn wait_preview(controller: &mut ProjectController, asset: AssetId) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while controller.material_preview_data(asset).is_none() {
            controller.poll_async();
            assert!(
                controller.material_preview_error(asset).is_none(),
                "{:?}",
                controller.material_preview_error(asset)
            );
            assert!(
                std::time::Instant::now() < deadline,
                "preview reader stalled"
            );
            std::thread::yield_now();
        }
    }

    #[test]
    fn material_preview_opens_from_browser_and_reads_optional_model_without_author_changes() {
        let (_dir, mut controller) = controller_fixture("MaterialPreview");
        let (material, model) = import_resources(&mut controller);
        let before = controller.image_authority_for_test();
        assert_eq!(
            controller.material_preview_models(),
            vec![(model, "Preview.cellmodel".into())]
        );
        assert!(
            controller
                .document_catalog()
                .unwrap()
                .iter()
                .any(|(id, _, kind)| *id == material && *kind == EditorKind::Material)
        );
        let old_document = controller.active_document();
        let selected =
            controller.select_browser_asset(&browser_entry("project", material.to_string()));
        assert!(selected.error_code.is_none());
        assert_eq!(controller.active_document(), old_document);
        let opened = controller.handle(
            "project",
            ProjectExplorerAction::OpenPinned {
                key: material.to_string(),
            },
        );
        assert!(opened.error_code.is_none());
        assert_eq!(
            controller.active_document(),
            Some((material, EditorKind::Material))
        );
        controller.request_material_preview(material, Some(model));
        wait_preview(&mut controller, material);
        let data = controller.material_preview_data(material).unwrap();
        assert_eq!(data.material.root.asset, material);
        assert_eq!(data.model.as_ref().unwrap().root.asset, model);
        assert_eq!(controller.image_authority_for_test(), before);
        controller.request_material_preview(material, None);
        wait_preview(&mut controller, material);
        assert!(
            controller
                .material_preview_data(material)
                .unwrap()
                .model
                .is_none()
        );
        assert_eq!(controller.image_authority_for_test(), before);
    }

    #[test]
    fn material_preview_wrong_model_kind_is_rejected_without_read_or_author_change() {
        let (_dir, mut controller) = controller_fixture("MaterialWrongModel");
        let (material, model) = import_resources(&mut controller);
        let before = controller.image_authority_for_test();
        controller.request_material_preview(material, Some(material));
        assert!(
            controller
                .material_preview_error(material)
                .unwrap()
                .contains("类型")
        );
        assert!(controller.material_previews.pending.is_none());
        controller.request_material_preview(model, None);
        assert!(
            controller
                .material_preview_error(model)
                .unwrap()
                .contains("类型")
        );
        assert!(controller.material_previews.pending.is_none());
        assert_eq!(controller.image_authority_for_test(), before);
    }

    #[test]
    fn material_preview_closed_request_cannot_publish_old_receipt() {
        let (_dir, mut controller) = controller_fixture("MaterialClosed");
        let (material, _) = import_resources(&mut controller);
        controller.request_material_preview(material, None);
        let old_key = controller.material_previews.pending.unwrap();
        let cancellation = controller.material_previews.read.token().unwrap();
        controller.close_document(material);
        assert!(cancellation.is_cancelled());
        assert!(controller.material_previews.read_in_flight());
        assert!(!controller.material_previews.accepts(old_key));
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while controller.material_previews.is_pending() {
            controller.poll_async();
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(controller.material_preview_data(material).is_none());
        assert!(controller.material_preview_error(material).is_none());
    }

    #[test]
    fn material_preview_model_switch_and_project_revision_discard_in_flight_inputs() {
        let (_dir, mut controller) = controller_fixture("MaterialNewRevision");
        let (material, model) = import_resources(&mut controller);
        controller.request_material_preview(material, None);
        let old_key = controller.material_previews.pending.unwrap();
        controller.request_material_preview(material, Some(model));
        assert!(!controller.material_previews.accepts(old_key));
        // A real project command advances the authority while the first read is outstanding.
        let rename = controller.handle(
            "project",
            ProjectExplorerAction::CommitRename {
                key: material.to_string(),
                name: "Renamed.cellmaterial".into(),
            },
        );
        assert!(
            drain_scene_tasks(&mut controller, rename)
                .iter()
                .all(|result| result.error_code.is_none())
        );
        wait_preview(&mut controller, material);
        let data = controller.material_preview_data(material).unwrap();
        let current = controller.image_authority_for_test().0;
        assert_ne!(current, old_key.project_revision);
        assert_eq!(data.material.project_revision, current);
        assert_eq!(data.model.as_ref().unwrap().project_revision, current);
        assert_eq!(data.model.as_ref().unwrap().root.asset, model);
    }

    #[test]
    fn material_preview_read_only_reopen_supports_saved_resources() {
        let (directory, mut writer) = controller_fixture("MaterialReadOnly");
        let (material, model) = import_resources(&mut writer);
        let mut reader = ProjectController::new();
        let initial = reader
            .apply_startup(DesktopProjectStartup::parse(
                Some(directory.path().join("MaterialReadOnly.cell").as_os_str()),
                Some(std::ffi::OsStr::new("read-only")),
            ))
            .unwrap();
        assert!(
            drain_scene_tasks(&mut reader, initial)
                .iter()
                .all(|result| result.error_code.is_none())
        );
        let before = reader.image_authority_for_test();
        assert_eq!(reader.material_preview_models().len(), 1);
        reader.request_material_preview(material, Some(model));
        wait_preview(&mut reader, material);
        assert_eq!(reader.image_authority_for_test(), before);
        assert!(!reader.has_project_write_access());
    }
    #[test]
    fn material_graph_read_stops_at_cancellation_checkpoint() {
        use super::super::read_tasks::test_support::CancelAfterBlob;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (_dir, mut controller) = controller_fixture("MaterialReadCancellation");
        let (material, model) = import_resources(&mut controller);
        let key = controller
            .material_preview_key(material, Some(model))
            .unwrap();
        let before = controller.image_authority_for_test();
        let reads = Arc::new(AtomicUsize::new(0));
        let session: ProjectSessionHandle = Arc::new(CancelAfterBlob {
            inner: controller.session.clone().unwrap(),
            reads: reads.clone(),
        });
        let context = OperationContext::default();
        let token = context.cancellation.clone();
        let result = pollster::block_on(load_preview_with_context(session, key, context));
        assert!(matches!(result, Err(PreviewReadError::Cancelled)));
        assert!(token.is_cancelled());
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert_eq!(controller.image_authority_for_test(), before);
    }
}
