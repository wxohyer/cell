//! One active, disposable material preview. Reads never create author documents or history.

use super::*;
use asset_preview::material_request::{MaterialPreviewInterest, MaterialPreviewKey as PreviewKey};
use asset_preview::preview_read::PreviewReadError;
use cell_3d::projection::{ProjectionLimits, ResourceVersion};
use cell_project::ProjectRevision;
use scene_editor::AssetResourceSnapshot;

const DESCRIPTOR_BYTES: u64 = 8 * 1024 * 1024;
const SOURCE_BYTES: u64 = 64 * 1024 * 1024;
const MODEL_OPTIONS: usize = 2048;
const MAX_KEY_BUSY_RETRIES: u8 = 8;

type KeyRetryScope = (u64, u64, Option<ProjectId>, Option<ProjectRevision>);

struct PreviewEvent {
    key: PreviewKey,
    result: Result<Arc<MaterialPreviewData>, PreviewReadError>,
}

pub(super) struct MaterialPreviewState {
    tasks: ProjectTaskHost<PreviewEvent>,
    pending: Option<PreviewKey>,
    completed: Option<PreviewEvent>,
    read: ReadTaskControl,
    interest: MaterialPreviewInterest,
    key_refresh_requested: bool,
    key_retry_scope: Option<KeyRetryScope>,
    key_busy_retries: u8,
    key_retry_at: Option<Instant>,
    busy_retries: u8,
    retry_at: Option<Instant>,
    author_source_active: bool,
    model_options: std::cell::RefCell<
        Option<(
            u64,
            Option<cell_project::ProjectRevision>,
            Vec<(AssetId, String)>,
        )>,
    >,
}

impl Default for MaterialPreviewState {
    fn default() -> Self {
        Self {
            tasks: ProjectTaskHost::new(),
            pending: None,
            completed: None,
            read: ReadTaskControl::default(),
            interest: MaterialPreviewInterest::default(),
            key_refresh_requested: false,
            key_retry_scope: None,
            key_busy_retries: 0,
            key_retry_at: None,
            busy_retries: 0,
            retry_at: None,
            author_source_active: false,
            model_options: Default::default(),
        }
    }
}

impl MaterialPreviewState {
    pub(super) fn invalidate_model_options(&mut self) {
        self.model_options.get_mut().take();
    }
    pub(super) fn use_author_source(&mut self, active: bool) {
        self.author_source_active = active;
        if active {
            self.read.cancel();
            // The author reader owns the visible material now. A legacy result
            // waiting for its final authorization must not install afterward.
            self.completed = None;
        }
    }
    pub(super) fn author_selection(&self, asset: AssetId) -> Option<(Option<AssetId>, u64)> {
        self.interest
            .wanted()
            .filter(|(id, _)| *id == asset)
            .map(|(_, model)| (model, self.interest.generation()))
    }
    fn reset_retry(&mut self) {
        self.busy_retries = 0;
        self.retry_at = None;
    }
    fn retry_due(&self) -> bool {
        self.retry_at.is_none_or(|at| Instant::now() >= at)
    }
    fn read_failed(&mut self, error: PreviewReadError) {
        match error {
            PreviewReadError::Cancelled => self.retry_at = None,
            PreviewReadError::Busy(_) if self.busy_retries < 32 => {
                self.busy_retries += 1;
                self.retry_at = Some(Instant::now() + Duration::from_millis(100));
                if let Some((material, model)) = self.interest.wanted() {
                    self.interest.retry(material, model);
                }
            }
            PreviewReadError::Busy(message) | PreviewReadError::Failed(message) => {
                self.retry_at = None;
                self.interest.fail_key(message);
            }
        }
    }
    pub(super) fn set_host_waker(&self, wake: eui_winit::HostWaker) {
        self.tasks.set_completion_waker(Some(wake));
    }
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
        self.author_source_active = false;
        self.read.cancel();
        // Consume old in-flight receipts before starting another reader, including across
        // project switches. At most one bundle plus one bounded read can be alive here.
        self.interest.reset();
        self.key_refresh_requested = false;
        self.completed = None;
        self.key_retry_scope = None;
        self.key_busy_retries = 0;
        self.key_retry_at = None;
        self.reset_retry();
    }

    #[cfg(test)]
    pub(super) fn debug_state(&self) -> String {
        format!(
            "key={:?} data_pr={:?} wanted={:?} retry={}",
            self.interest.key(),
            self.interest
                .data()
                .map(|data| data.material.project_revision),
            self.interest.wanted(),
            self.busy_retries
        )
    }
    pub(super) fn is_pending(&self) -> bool {
        if self.author_source_active {
            return self.read_in_flight();
        }
        self.interest.is_pending(
            self.tasks.is_pending(),
            self.pending.is_some()
                || self.completed.is_some()
                || (self.key_refresh_requested && self.interest.error().is_none()),
        )
    }

    pub(super) fn read_in_flight(&self) -> bool {
        self.tasks.is_pending() || self.pending.is_some()
    }
}

impl ProjectController {
    /// Session history can change the current resource version without advancing
    /// Published. Revalidate its exact key after author reads finish; an unchanged
    /// key retains the existing immutable preview and performs no payload read.
    pub(super) fn invalidate_saved_material_preview_key(&mut self) {
        let Some((material, model)) = self.previews.material_previews.interest.wanted() else {
            return;
        };
        self.previews.material_previews.key_refresh_requested = true;
        self.previews.material_previews.key_busy_retries = 0;
        self.previews.material_previews.key_retry_at = None;
        self.previews.material_previews.reset_retry();
        if self.previews.material_previews.interest.error().is_some() {
            self.previews.material_previews.interest.retry(material, model);
        }
    }

    /// Release heavy immutable inputs when the central host leaves the material viewer.
    pub fn clear_material_preview(&mut self) {
        if self.previews.author_material_previews.wanted_asset().is_some() {
            self.previews.author_material_previews.reset();
        }
        if self.previews.material_previews.interest.wanted().is_some() {
            self.previews.material_previews.reset();
        } else {
            self.previews.material_previews.use_author_source(false);
        }
    }

    /// Select the active preview's immutable inputs. Primitive choices use `model: None`.
    /// Inactive tabs retain only their lightweight view preferences in the document host.
    pub fn request_material_preview(&mut self, material: AssetId, model: Option<AssetId>) -> bool {
        let old_wanted = self.previews.material_previews.interest.wanted();
        if !self.previews.material_previews.interest.request(
            material,
            model,
            self.current_project_id(),
            self.document_revision,
        ) {
            return false;
        }
        if old_wanted != Some((material, model)) {
            self.previews.material_previews.reset_retry();
        }
        self.previews.material_previews.read.cancel();
        self.start_material_preview();
        true
    }

    pub fn retry_material_preview(&mut self, material: AssetId, model: Option<AssetId>) -> bool {
        self.retry_material_author_read(material);
        self.retry_author_material_preview(material);
        if self.previews.material_previews.interest.wanted() != Some((material, model)) {
            return self.request_material_preview(material, model);
        }
        self.previews.material_previews.interest.retry(material, model);
        self.previews.material_previews.key_busy_retries = 0;
        self.previews.material_previews.key_retry_at = None;
        self.previews.material_previews.reset_retry();
        self.start_material_preview()
    }

    pub fn material_preview_data(&self, asset: AssetId) -> Option<Arc<MaterialPreviewData>> {
        let key = self.previews.material_previews.interest.key()?;
        (key.material.asset == asset
            && !self.previews.material_previews.key_refresh_requested
            && self.current_project_id() == Some(key.project)
            && self.document_revision == Some(key.project_revision))
        .then(|| self.previews.material_previews.interest.data().cloned())
        .flatten()
    }

    pub fn material_preview_error(&self, asset: AssetId) -> Option<&str> {
        (self.previews.material_previews.interest.wanted().map(|(id, _)| id) == Some(asset))
            .then(|| self.previews.material_previews.interest.error())
            .flatten()
    }

    /// Saved Models only; the list is authorized through the existing session Catalog.
    pub fn material_preview_models(&self) -> Vec<(AssetId, String)> {
        let generation = self.session_binding_generation;
        let revision = self.document_revision;
        if let Some((bound, baseline, models)) =
            self.previews.material_previews.model_options.borrow().as_ref()
            && *bound == generation
            && *baseline == revision
        {
            return models.clone();
        }
        // The dropdown is presentation metadata, not a reason to contend with
        // the author/texture reader on every frame of the first preview.
        if self.tasks.is_pending() || self.background_read_in_flight() {
            return Vec::new();
        }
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
        *self.previews.material_previews.model_options.borrow_mut() =
            Some((generation, revision, result.clone()));
        result
    }

    pub(super) fn forget_material_preview(&mut self, asset: AssetId) {
        if self.previews.author_material_previews.wanted_asset() == Some(asset) {
            self.previews.author_material_previews.reset();
        }
        if self.previews.material_previews.interest.wanted().map(|(id, _)| id) == Some(asset) {
            self.previews.material_previews.reset();
        }
    }

    fn material_preview_key(
        &self,
        material: AssetId,
        model: Option<AssetId>,
    ) -> Result<PreviewKey, PreviewReadError> {
        let session = self.session.as_ref().ok_or("未打开项目")?;
        let snapshot = session
            .current_explorer_snapshot()
            .map_err(PreviewReadError::from)?;
        let project = session.manifest().project_id;
        let catalog = session.current_catalog().map_err(PreviewReadError::from)?;
        let latest = session
            .current_explorer_snapshot()
            .map_err(PreviewReadError::from)?;
        if catalog.project_id != project
            || snapshot.project_id != project
            || latest.project_id != project
            || latest.generation != snapshot.generation
            || Some(ProjectRevision::new(snapshot.generation)) != self.document_revision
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
            generation: self.previews.material_previews.interest.generation(),
            material: version(material, AssetKind::Material)?,
            model: model
                .map(|model| version(model, AssetKind::Model))
                .transpose()?,
        })
    }

    pub(super) fn refresh_material_preview(&mut self) -> bool {
        if self.previews.material_previews.pending.is_some_and(|p| {
            Some(p.project) != self.current_project_id()
                || Some(p.project_revision) != self.document_revision
        }) {
            self.previews.material_previews.read.cancel();
        }
        let Some((material, model)) = self.previews.material_previews.interest.wanted() else {
            return false;
        };
        // Retry only the same host binding, interest and published baseline. A
        // normal repeated view demand must not restart an exhausted Busy budget.
        let scope = (
            self.session_binding_generation,
            self.previews.material_previews.interest.generation(),
            self.current_project_id(),
            self.document_revision,
        );
        if self.previews.material_previews.key_retry_scope != Some(scope) {
            self.previews.material_previews.key_retry_scope = Some(scope);
            self.previews.material_previews.key_busy_retries = 0;
            self.previews.material_previews.key_retry_at = None;
            self.previews.material_previews.completed = None;
            self.previews.material_previews.interest.retry(material, model);
        }
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Material)
            || !self.previews.material_previews.retry_due()
            || self.previews.material_previews.read_in_flight()
            || self.previews.material_previews.interest.error().is_some()
            || self
                .previews.material_previews
                .key_retry_at
                .is_some_and(|at| Instant::now() < at)
        {
            return false;
        }
        match self.material_preview_key(material, model) {
            Ok(key) => {
                if self
                    .previews.material_previews
                    .interest
                    .key()
                    .is_some_and(|old| old != key)
                {
                    self.previews.material_previews.reset_retry();
                }
                self.previews.material_previews.interest.set_key(key);
                self.previews.material_previews.key_refresh_requested = false;
                self.previews.material_previews.key_busy_retries = 0;
                self.previews.material_previews.key_retry_at = None;
                true
            }
            Err(PreviewReadError::Busy(_))
                if self.previews.material_previews.key_busy_retries < MAX_KEY_BUSY_RETRIES =>
            {
                let delay = 16_u64 << self.previews.material_previews.key_busy_retries.min(3);
                self.previews.material_previews.key_busy_retries += 1;
                self.previews.material_previews.key_retry_at =
                    Some(Instant::now() + Duration::from_millis(delay));
                false
            }
            Err(error) => {
                self.previews.material_previews.key_retry_at = None;
                self.previews.material_previews.interest.fail_key(error.to_string());
                false
            }
        }
    }

    fn start_material_preview(&mut self) -> bool {
        if self.previews.material_previews.author_source_active {
            return false;
        }
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Material)
            || !self.previews.material_previews.retry_due()
            || self.previews.material_previews.pending.is_some()
            || self.previews.material_previews.tasks.is_pending()
            || self.previews.material_previews.completed.is_some()
            || self.previews.material_previews.interest.error().is_some()
        {
            return false;
        }
        if self.previews.material_previews.interest.data().is_some()
            && !self.previews.material_previews.key_refresh_requested
            && self.previews.material_previews.interest.key().is_some_and(|key| {
                Some(key.project) == self.current_project_id()
                    && Some(key.project_revision) == self.document_revision
            })
        {
            return false;
        }
        // A retained old bundle must not prevent acquiring the current request key.
        if !self.refresh_material_preview()
            || !self.previews.material_previews.retry_due()
            || self.previews.material_previews.interest.error().is_some()
            || self.previews.material_previews.interest.data().is_some()
        {
            return false;
        }
        let Some(key) = self.previews.material_previews.interest.key() else {
            return false;
        };
        let Some(session) = self.session.clone() else {
            return false;
        };
        self.previews.material_previews.pending = Some(key);
        let context = self
            .previews.material_previews
            .read
            .begin(cell_storage::OperationPriority::Normal);
        let cache = self.resource_cache.clone();
        let dispatch = self.previews.material_previews.tasks.dispatch(move || async move {
            let result = load_preview_with_cache(session, key, context, Some(cache)).await;
            PreviewEvent { key, result }
        });
        match dispatch {
            Ok(ProjectTaskDispatch::Pending) => true,
            result => {
                self.previews.material_previews.pending = None;
                self.previews.material_previews.read.finish();
                self.previews.material_previews
                    .interest
                    .dispatch_failed(match result {
                        Err(error) => format!("材质预览任务未启动：{error}"),
                        _ => "材质预览读取忙碌，请重试".into(),
                    });
                false
            }
        }
    }

    pub(super) fn poll_material_preview(&mut self) -> Option<ProjectControllerOutcome> {
        if let Some(event) = self.previews.material_previews.tasks.poll() {
            let pending = self.previews.material_previews.pending.take();
            if self.previews.material_previews.read.finish() {
                self.refresh_material_preview();
                self.start_material_preview();
                return Some(outcome("已丢弃取消的材质读取回执"));
            }
            match event {
                Ok(event) if pending == Some(event.key) => {
                    self.previews.material_previews.completed = Some(event);
                }
                Err(error)
                    if pending.is_some_and(|key| self.previews.material_previews.interest.accepts(key)) =>
                {
                    self.previews.material_previews
                        .interest
                        .dispatch_failed(format!("材质预览读取失败：{error}"));
                }
                _ => {}
            }
        }
        if self.previews.material_previews.completed.is_some() {
            // Keep one original completion while its synchronous authorization
            // probe is Busy. Never install against the previously cached key.
            let verified = self.refresh_material_preview();
            if !verified
                && self.previews.material_previews.interest.error().is_none()
                && self.previews.material_previews.completed.is_some()
            {
                return None;
            }
            if let Some(event) = self.previews.material_previews.completed.take()
                && verified
                && self.previews.material_previews.interest.accepts(event.key)
            {
                match event.result {
                    Ok(data) => {
                        self.previews.material_previews.interest.install(event.key, data);
                        self.previews.material_previews.reset_retry();
                    }
                    Err(PreviewReadError::Cancelled) => {}
                    Err(error) => self.previews.material_previews.read_failed(error),
                }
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
    let reader = scene_editor::ProjectSceneReadPort::new(session.as_ref());
    let reader = super::scene_read_retry::RetryingSceneReadPort::new(&reader);
    let read = |root, kind, demand| {
        // Backoff is per immutable catalog/generation/blob stage. Already read
        // descriptors and payloads are not replayed when a later stage is Busy.
        AssetResourceSnapshot::load_with_reader(
            &reader,
            root,
            kind,
            scene_editor::SceneSnapshotRequest {
                project: key.project,
                revision: key.project_revision,
                limits,
                context: context.clone().with_budget(DESCRIPTOR_BYTES + SOURCE_BYTES),
            },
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
pub(super) mod tests {
    use super::super::tests::{controller_fixture, drain_scene_tasks};
    use super::*;
    use cell_3d::asset::{
        AlphaMode, CoordinateSystem, LocalId, MaterialDraft, MaterialModel, ModelAsset, ModelNode,
        ResourceDraftData, ResourceImportDraft, Transform,
    };
    use cell_project::{
        CandidateAssetKey, ImportBudget, ImportCandidateAsset, ImportCandidateGraph,
    };

    #[test]
    fn material_preview_busy_is_backed_off_and_bounded_but_budget_failure_is_terminal() {
        let (_dir, mut controller) = controller_fixture("MaterialBusyPolicy");
        let (material, _) = import_resources(&mut controller);
        controller.previews.material_previews.interest.request(
            material,
            None,
            controller.current_project_id(),
            controller.document_revision,
        );
        let before = controller.image_authority_for_test();
        controller
            .previews.material_previews
            .read_failed(PreviewReadError::Busy("occupied".into()));
        assert!(controller.material_preview_error(material).is_none());
        assert_eq!(controller.previews.material_previews.busy_retries, 1);
        assert!(!controller.previews.material_previews.retry_due());
        assert!(!controller.start_material_preview());
        for _ in 1..32 {
            controller
                .previews.material_previews
                .read_failed(PreviewReadError::Busy("occupied".into()));
        }
        assert_eq!(controller.previews.material_previews.busy_retries, 32);
        controller
            .previews.material_previews
            .read_failed(PreviewReadError::Busy("occupied".into()));
        assert_eq!(
            controller.material_preview_error(material),
            Some("occupied")
        );
        controller.previews.material_previews.interest.retry(material, None);
        controller.previews.material_previews.reset_retry();
        controller.previews.material_previews.read_failed(
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::BudgetExceeded,
                "read material",
                "resource bytes",
            )
            .into(),
        );
        assert_eq!(
            controller.material_preview_error(material),
            Some("resource bytes")
        );
        assert_eq!(controller.previews.material_previews.busy_retries, 0);
        assert_eq!(controller.image_authority_for_test(), before);
    }

    fn import_resources(controller: &mut ProjectController) -> (AssetId, AssetId) {
        let (prepared, material, model) = prepare_preview_resources(controller, true);
        let session = controller.session.clone().unwrap();
        let result = pollster::block_on(session.apply_prepared(prepared)).unwrap();
        assert!(matches!(result.status, ProjectCommandStatus::Applied));
        controller.refresh();
        (material, model.unwrap())
    }

    pub(in crate::project_controller) fn prepare_preview_resources(
        controller: &mut ProjectController,
        with_model: bool,
    ) -> (
        cell_project::ProjectPreparedCommand,
        AssetId,
        Option<AssetId>,
    ) {
        let session = controller.session.clone().unwrap();
        let revision = controller.image_authority_for_test().0;
        pollster::block_on(async {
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
                            extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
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
                        thumbnail_view: Default::default(),
                    }),
                ),
            ];
            let graph = ImportCandidateGraph {
                assets: drafts
                    .into_iter()
                    .filter(|(_, kind, _)| with_model || *kind != AssetKind::Model)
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
            let model = prepared
                .preview()
                .imported_assets
                .get(&CandidateAssetKey::new("Preview.cellmodel").unwrap())
                .map(|record| record.asset);
            (prepared, material, model)
        })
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
        assert!(controller.previews.material_previews.pending.is_none());
        controller.request_material_preview(model, None);
        assert!(
            controller
                .material_preview_error(model)
                .unwrap()
                .contains("类型")
        );
        assert!(controller.previews.material_previews.pending.is_none());
        assert_eq!(controller.image_authority_for_test(), before);
    }

    #[test]
    fn material_preview_closed_request_cannot_publish_old_receipt() {
        let (_dir, mut controller) = controller_fixture("MaterialClosed");
        let (material, _) = import_resources(&mut controller);
        controller.request_material_preview(material, None);
        let old_key = controller.previews.material_previews.pending.unwrap();
        let cancellation = controller.previews.material_previews.read.token().unwrap();
        controller.close_document(material);
        assert!(cancellation.is_cancelled());
        assert!(controller.previews.material_previews.read_in_flight());
        assert!(!controller.previews.material_previews.interest.accepts(old_key));
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while controller.previews.material_previews.is_pending() {
            controller.poll_async();
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(controller.material_preview_data(material).is_none());
        assert!(controller.material_preview_error(material).is_none());
    }

    #[test]
    fn material_author_source_retires_saved_preview_waiting_for_final_authorization() {
        let (_dir, mut controller) = controller_fixture("MaterialAuthorDeferredPreview");
        let (material, _) = import_resources(&mut controller);
        let before = controller.image_authority_for_test();
        controller.request_material_preview(material, None);
        assert!(controller.previews.material_previews.pending.is_some());

        // Delay only the final metadata admission while the real resource worker
        // finishes. Its result must never cross the switch to the author source.
        controller.external_command_pending = true;
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while controller.previews.material_previews.completed.is_none() {
            controller.poll_material_preview();
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(
            controller
                .previews.material_previews
                .completed
                .as_ref()
                .unwrap()
                .result
                .is_ok()
        );
        controller.previews.material_previews.use_author_source(true);
        controller.external_command_pending = false;
        controller.poll_material_preview();

        assert!(controller.previews.material_previews.completed.is_none());
        assert!(controller.material_preview_data(material).is_none());
        assert!(!controller.previews.material_previews.is_pending());
        assert_eq!(controller.image_authority_for_test(), before);
    }

    #[test]
    fn material_preview_model_switch_and_project_revision_discard_in_flight_inputs() {
        let (_dir, mut controller) = controller_fixture("MaterialNewRevision");
        let (material, model) = import_resources(&mut controller);
        controller.request_material_preview(material, None);
        let old_key = controller.previews.material_previews.pending.unwrap();
        controller.request_material_preview(material, Some(model));
        assert!(!controller.previews.material_previews.interest.accepts(old_key));
        // A confirmed rename changes memory authority; explicit Save advances Published.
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
        assert_eq!(
            controller.image_authority_for_test().0,
            old_key.project_revision
        );
        let saved = controller.save_project();
        assert!(
            drain_scene_tasks(&mut controller, saved)
                .iter()
                .all(|result| result.error_code.is_none())
        );
        assert!(!controller.has_pending_publication());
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
