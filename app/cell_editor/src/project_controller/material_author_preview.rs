//! Two-stage confirmed-author Material inputs on the existing Session/cache/read gate.
//! A sealed Anchor can display base parameters before the complete frozen closure.
//! Neither source borrows Saved authority; every display qualification checks live rights.
use super::read_tasks::{ReadLane, ReadTaskControl};
use super::*;
use crate::frozen_resource_input::{MaterialReadLimits, freeze_author_material};
use asset_preview::material_data::{MaterialPreviewInput, MaterialPreviewSource};
use cell_3d::projection::ResourceVersion;
use cell_project::{ProjectEditCursor, ProjectRevision};
#[cfg(not(target_arch = "wasm32"))]
type SessionWeak = std::sync::Weak<dyn cell_project::ProjectSessionPort + Send + Sync>;
#[cfg(target_arch = "wasm32")]
type SessionWeak = std::rc::Weak<dyn cell_project::ProjectSessionPort>;
#[cfg(not(target_arch = "wasm32"))]
fn weak_session(session: &ProjectSessionHandle) -> SessionWeak {
    Arc::downgrade(session)
}
#[cfg(target_arch = "wasm32")]
fn weak_session(session: &ProjectSessionHandle) -> SessionWeak {
    std::rc::Rc::downgrade(session)
}

#[derive(Clone)]
struct Intent {
    project: ProjectId,
    asset: AssetId,
    revision: ProjectRevision,
    cursor: Option<ProjectEditCursor>,
    session_generation: u64,
    session: SessionWeak,
    author_revision: u64,
    saved: Option<AssetRevisionId>,
    dirty: bool,
    body: cell_project::WeakProjectDocumentBytes,
    model: Option<AssetId>,
    selection_generation: u64,
}
impl PartialEq for Intent {
    fn eq(&self, b: &Self) -> bool {
        self.project == b.project
            && self.asset == b.asset
            && self.revision == b.revision
            && self.cursor == b.cursor
            && self.session_generation == b.session_generation
            && self.session.ptr_eq(&b.session)
            && self.author_revision == b.author_revision
            && self.saved == b.saved
            && self.dirty == b.dirty
            && self
                .body
                .upgrade()
                .zip(b.body.upgrade())
                .is_some_and(|(a, b)| a.ptr_eq(&b))
            && self.model == b.model
            && self.selection_generation == b.selection_generation
    }
}
impl Eq for Intent {}
struct Reply {
    key: Intent,
    session: ProjectSessionHandle,
    cache: Arc<editor_resources::resource_cache::ResourceCache>,
    result: Result<Arc<MaterialPreviewInput>, ProjectSessionPortError>,
    parameters: bool,
}
pub(super) struct MaterialAuthorPreviewState {
    tasks: ProjectTaskHost<Reply>,
    read: ReadTaskControl,
    pending: Option<Intent>,
    wanted: Option<AssetId>,
    key: Option<Intent>,
    input: Option<Arc<MaterialPreviewInput>>,
    parameters: Option<Arc<MaterialPreviewInput>>,
    error: Option<String>,
    retries: u8,
    authorized_assets: Arc<[AssetId]>,
    awaiting_validation: bool,
}
impl Default for MaterialAuthorPreviewState {
    fn default() -> Self {
        Self {
            tasks: ProjectTaskHost::new(),
            read: Default::default(),
            pending: None,
            wanted: None,
            key: None,
            input: None,
            parameters: None,
            error: None,
            retries: 0,
            authorized_assets: Arc::from([]),
            awaiting_validation: false,
        }
    }
}
impl MaterialAuthorPreviewState {
    pub(super) fn wanted_asset(&self) -> Option<AssetId> {
        self.wanted
    }
    pub(super) fn set_host_waker(&self, wake: eui_winit::HostWaker) {
        self.tasks.set_completion_waker(Some(wake));
    }
    pub(super) fn cancel_read(&self) {
        self.read.cancel();
    }
    pub(super) fn read_in_flight(&self) -> bool {
        self.pending.is_some() || self.tasks.is_pending()
    }
    pub(super) fn worker_pending(&self) -> bool {
        self.tasks.is_pending()
    }
    // The existing completion waker wakes the Host when a read (including its
    // cancellable Busy backoff) finishes. A running worker needs no UI polling.
    pub(super) fn needs_background_poll(&self) -> bool {
        !self.tasks.is_pending() && self.is_pending()
    }
    pub(super) fn is_pending(&self) -> bool {
        self.read_in_flight()
            || self.awaiting_validation
            || (self.wanted.is_some() && self.input.is_none() && self.error.is_none())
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
        self.wanted = None;
        self.key = None;
        self.input = None;
        self.parameters = None;
        self.error = None;
        self.retries = 0;
        self.awaiting_validation = false;
        self.authorized_assets = Arc::from([]);
    }
}
fn fail(code: ProjectSessionErrorCode, msg: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "author Material preview", msg)
}
impl ProjectController {
    #[cfg(test)]
    pub(crate) fn material_author_preview_state_for_test(&self, asset: AssetId) -> String {
        let state = &self.previews.author_material_previews;
        let recovery = "memory authoring disabled";
        format!(
            "wanted={:?} key={} read={} worker={} cancelled={} pending={} parameters={} full={} validating={} retries={} error={:?} active={:?} pending_op={} author_requested={} lane={} model_pending={} recipe_pending={} draft_pending={} qualify={:?} recovery={}",
            state.wanted,
            state.key.is_some(),
            state.read_in_flight(),
            state.worker_pending(),
            state.read.is_cancelled(),
            state.pending.is_some(),
            state.parameters.is_some(),
            state.input.is_some(),
            state.awaiting_validation,
            state.retries,
            state.error,
            self.active_document(),
            self.has_pending_operation(),
            self.material_author_read_requested(),
            self.read_metadata_admitted(ReadLane::AuthorMaterial),
            self.previews.model_previews.is_pending(),
            self.previews.recipe_previews.is_pending(),
            self.previews.material_draft_previews.is_pending(),
            self.qualify_author_material_input(asset)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            recovery
        )
    }
    fn author_material_preview_intent(
        &self,
        asset: AssetId,
    ) -> Result<Intent, ProjectSessionPortError> {
        let session = self
            .session
            .as_ref()
            .ok_or_else(|| fail(ProjectSessionErrorCode::NotFound, "未打开项目"))?;
        let author = self
            .cached_material_author(asset)
            .ok_or_else(|| fail(ProjectSessionErrorCode::Busy, "完整材质作者基线尚未就绪"))?;
        let cursor = session.author_cursor()?;
        if self.active_document() != Some((asset, EditorKind::Material)) {
            return Err(fail(
                ProjectSessionErrorCode::RevisionConflict,
                "材质作者视图/PR已改变",
            ));
        }
        // This strict authority query validates project, full PR and permission
        // without constructing a blocking, whole-catalog Explorer projection.
        session.authorize_asset_views(author.project, &[asset], author.project_revision)?;
        if session.author_cursor()? != cursor {
            return Err(fail(
                ProjectSessionErrorCode::RevisionConflict,
                "材质授权期间作者cursor改变",
            ));
        }
        let (model, selection_generation) = self
            .previews.material_previews
            .author_selection(asset)
            .unwrap_or((None, 0));
        Ok(Intent {
            project: author.project,
            asset,
            revision: author.project_revision,
            cursor,
            session_generation: self.session_binding_generation,
            session: weak_session(session),
            author_revision: author.document.revision,
            saved: author.saved_revision,
            dirty: author.document.dirty,
            body: author.document.bytes.downgrade(),
            model,
            selection_generation,
        })
    }
    /// Model choice remains the existing Material viewer's selection; caller supplies no authority.
    pub(super) fn retry_author_material_preview(&mut self, asset: AssetId) {
        if self.previews.author_material_previews.wanted == Some(asset) {
            self.previews.author_material_previews.error = None;
            self.previews.author_material_previews.retries = 0;
        }
    }
    pub fn request_author_material_preview(&mut self, asset: AssetId) -> bool {
        if self.previews.author_material_previews.wanted != Some(asset) {
            // Retire the prior target's error/data, keeping any in-flight receipt
            // owned until the existing cancellation/drain path consumes it.
            self.previews.author_material_previews.reset();
        }
        self.previews.material_previews.use_author_source(true);
        self.previews.author_material_previews.wanted = Some(asset);
        self.refresh_author_material_preview();
        self.start_author_material_preview()
    }
    /// A separate, explicitly root-only source. It is never offered to the
    /// complete Draft/Inspector qualification path.
    pub fn material_parameters_preview_input(
        &self,
        asset: AssetId,
    ) -> Option<Arc<MaterialPreviewInput>> {
        let state = &self.previews.author_material_previews;
        let key = state.key.as_ref()?;
        let input = state.parameters.as_ref()?;
        if state.wanted != Some(asset)
            || state.error.is_some()
            || self.has_pending_operation()
            || !self.cached_author_material_intent_matches(key)
        {
            return None;
        }
        let MaterialPreviewSource::AuthorParameters(anchor) = &input.source else {
            return None;
        };
        let root = anchor.key();
        if root.project != key.project
            || root.asset != asset
            || root.project_revision != key.revision
            || root.author_cursor != key.cursor
            || root.author_revision != key.author_revision
            || root.saved_revision != key.saved
            || root.dirty != key.dirty
        {
            return None;
        }
        match self.author_material_preview_intent(asset) {
            Ok(current) if &current == key => Some(input.clone()),
            _ => None,
        }
    }
    fn cached_author_material_intent_matches(&self, key: &Intent) -> bool {
        self.active_document() == Some((key.asset, EditorKind::Material))
            && self
                .cached_material_author(key.asset)
                .is_some_and(|author| {
                    key.project == author.project
                        && key.revision == author.project_revision
                        && key.author_revision == author.document.revision
                        && key.saved == author.saved_revision
                        && key.dirty == author.document.dirty
                        && key
                            .body
                            .upgrade()
                            .is_some_and(|body| body.ptr_eq(&author.document.bytes))
                        && key.session_generation == self.session_binding_generation
                        && self
                            .session
                            .as_ref()
                            .is_some_and(|session| key.session.ptr_eq(&weak_session(session)))
                        && (key.model, key.selection_generation)
                            == self
                                .previews.material_previews
                                .author_selection(key.asset)
                                .unwrap_or((None, 0))
                })
    }
    pub fn author_material_preview_input(
        &self,
        asset: AssetId,
    ) -> Option<Arc<MaterialPreviewInput>> {
        if self.previews.author_material_previews.awaiting_validation
            || self.previews.material_draft_previews.worker_pending()
        {
            return None;
        }
        self.qualify_author_material_input(asset).ok()
    }
    pub(super) fn qualify_author_material_input(
        &self,
        asset: AssetId,
    ) -> Result<Arc<MaterialPreviewInput>, ProjectSessionPortError> {
        let state = &self.previews.author_material_previews;
        if state.wanted != Some(asset)
            || state.read_in_flight()
            || state.input.is_none()
            || self.has_pending_operation()
        {
            return Err(fail(
                ProjectSessionErrorCode::Busy,
                "材质来源等待当前读/写仲裁",
            ));
        }
        let current = self.author_material_preview_intent(asset)?;
        if state.key.as_ref() != Some(&current) {
            return Err(fail(
                ProjectSessionErrorCode::RevisionConflict,
                "材质来源完整Frame基线改变",
            ));
        }
        let input = state
            .input
            .as_ref()
            .ok_or_else(|| fail(ProjectSessionErrorCode::Busy, "材质来源尚未完整"))?;
        let MaterialPreviewSource::Author(source) = &input.source else {
            return Err(fail(
                ProjectSessionErrorCode::InvalidTarget,
                "不是完整Author source",
            ));
        };
        let key = source.key();
        if key.project != current.project
            || key.asset != asset
            || key.project_revision != current.revision
            || key.author_cursor != current.cursor
            || key.author_revision != current.author_revision
            || key.saved_revision != current.saved
            || key.dirty != current.dirty
        {
            return Err(fail(
                ProjectSessionErrorCode::RevisionConflict,
                "完整Author source key改变",
            ));
        }
        let session = self
            .session
            .as_ref()
            .ok_or_else(|| fail(ProjectSessionErrorCode::InvalidTarget, "Session已退休"))?;
        if source
            .resources()
            .prepared
            .cache
            .as_ref()
            .is_none_or(|cache| !Arc::ptr_eq(cache, &self.resource_cache))
        {
            return Err(fail(
                ProjectSessionErrorCode::InvalidTarget,
                "Author source Cache owner改变",
            ));
        }
        session.authorize_asset_views(
            current.project,
            &state.authorized_assets,
            current.revision,
        )?;
        if session.author_cursor()? != current.cursor {
            return Err(fail(
                ProjectSessionErrorCode::RevisionConflict,
                "来源权限检查期间cursor改变",
            ));
        }
        Ok(input.clone())
    }
    fn retry_author_material_install(&mut self) {
        let Some(asset) = self.previews.author_material_previews.wanted else {
            return;
        };
        if !self.previews.author_material_previews.awaiting_validation {
            return;
        }
        match self.qualify_author_material_input(asset) {
            Ok(_) => {
                self.previews.author_material_previews.awaiting_validation = false;
                self.previews.author_material_previews.retries = 0;
            }
            Err(e) if e.code() == ProjectSessionErrorCode::Busy => {} // Hold same sealed candidate/context; no new IO/retry inflation.
            Err(e) => {
                self.previews.author_material_previews.awaiting_validation = false;
                self.previews.author_material_previews.input = None;
                self.previews.author_material_previews.parameters = None;
                self.previews.author_material_previews.error = Some(e.to_string());
            }
        }
    }
    pub fn author_material_preview_error(&self, asset: AssetId) -> Option<&str> {
        (self.previews.author_material_previews.wanted == Some(asset))
            .then_some(self.previews.author_material_previews.error.as_deref())
            .flatten()
            .or_else(|| {
                self.material_author_frame(asset)
                    .and_then(|frame| frame.error)
            })
    }
    fn refresh_author_material_preview(&mut self) {
        let Some(asset) = self.previews.author_material_previews.wanted else {
            return;
        };
        if self.active_document() != Some((asset, EditorKind::Material)) {
            // Cancelled worker keeps its receipt/read slot until drained. An
            // inactive stale wanted Material must never start another reader.
            self.previews.author_material_previews.reset();
            self.previews.material_previews.use_author_source(false);
            return;
        }
        if let Some(error) = self.material_author_read_error(asset).map(str::to_owned) {
            self.previews.author_material_previews.read.cancel();
            self.previews.author_material_previews.input = None;
            self.previews.author_material_previews.parameters = None;
            self.previews.author_material_previews.awaiting_validation = false;
            self.previews.author_material_previews.error = Some(error);
            return;
        }
        if self.has_pending_operation() || self.previews.material_draft_previews.read_in_flight() {
            // Root command/author workers own the Session gate. Retain only the
            // cache; the getter withholds qualification and reauthorizes after
            // completion, including NoChange without requiring a new source read.
            return;
        }
        if self.previews.author_material_previews.read_in_flight() {
            // A worker may occupy the Session resource gate. Avoid scheduler
            // queries competing with its strict asynchronous reads: this only
            // retains cached data, never display permission. The parameter
            // getter still requires fresh cursor/permission proof on every use.
            let same =
                self.previews.author_material_previews
                    .key
                    .as_ref()
                    .is_some_and(|key| {
                        self.cached_material_author(asset).is_some_and(|author| {
                            key.project == author.project
                                && key.revision == author.project_revision
                                && key.author_revision == author.document.revision
                                && key.saved == author.saved_revision
                                && key.dirty == author.document.dirty
                                && key
                                    .body
                                    .upgrade()
                                    .is_some_and(|body| body.ptr_eq(&author.document.bytes))
                                && key.session_generation == self.session_binding_generation
                                && self.session.as_ref().is_some_and(|session| {
                                    key.session.ptr_eq(&weak_session(session))
                                })
                                && (key.model, key.selection_generation)
                                    == self
                                        .previews.material_previews
                                        .author_selection(asset)
                                        .unwrap_or((None, 0))
                        })
                    });
            if !same {
                self.previews.author_material_previews.read.cancel();
                self.previews.author_material_previews.input = None;
                self.previews.author_material_previews.parameters = None;
                self.previews.author_material_previews.awaiting_validation = false;
            }
            return;
        }
        match self.author_material_preview_intent(asset) {
            Ok(key) => {
                if self.previews.author_material_previews.key.as_ref() != Some(&key) {
                    self.previews.author_material_previews.read.cancel();
                    self.previews.author_material_previews.input = None;
                    self.previews.author_material_previews.parameters = None;
                    self.previews.author_material_previews.awaiting_validation = false;
                    self.previews.author_material_previews.error = None;
                    self.previews.author_material_previews.key = Some(key);
                    self.previews.author_material_previews.retries = 0;
                }
            }
            Err(error) if error.code() == ProjectSessionErrorCode::Busy => {}
            Err(error) => {
                self.previews.author_material_previews.read.cancel();
                self.previews.author_material_previews.input = None;
                self.previews.author_material_previews.parameters = None;
                self.previews.author_material_previews.awaiting_validation = false;
                self.previews.author_material_previews.key = None;
                self.previews.author_material_previews.error = Some(error.to_string());
            }
        }
    }
    fn start_author_material_preview(&mut self) -> bool {
        let state = &self.previews.author_material_previews;
        if state.read_in_flight()
            || state.input.is_some()
            || state.error.is_some()
            || !self.read_metadata_admitted(ReadLane::AuthorMaterial)
        {
            return false;
        }
        self.refresh_author_material_preview();
        let Some(key) = self.previews.author_material_previews.key.clone() else {
            return false;
        };
        if self.previews.author_material_previews.error.is_some() {
            return false;
        }
        let Some(session) = self.session.clone() else {
            return false;
        };
        let cache = self.resource_cache.clone();
        let context = self
            .previews.author_material_previews
            .read
            .begin(cell_storage::OperationPriority::Normal);
        self.previews.author_material_previews.pending = Some(key.clone());
        let parameters = self.previews.author_material_previews.parameters.is_none();
        match self
            .previews.author_material_previews
            .tasks
            .dispatch(move || async move {
                let result = load_author_material_preview_recovering(
                    &session,
                    &key,
                    &context,
                    cache.clone(),
                    parameters,
                )
                .await;
                Reply {
                    key,
                    session,
                    cache,
                    result,
                    parameters,
                }
            }) {
            Ok(ProjectTaskDispatch::Pending) => true,
            _ => {
                self.previews.author_material_previews.pending = None;
                self.previews.author_material_previews.read.finish();
                self.previews.author_material_previews.error = Some("材质完整作者读取未启动".into());
                false
            }
        }
    }
    pub(super) fn poll_author_material_preview(&mut self) -> Option<ProjectControllerOutcome> {
        if let Some(reply) = self.previews.author_material_previews.tasks.poll() {
            let pending = self.previews.author_material_previews.pending.take();
            let cancelled = self.previews.author_material_previews.read.finish();
            self.refresh_author_material_preview();
            let reply = match reply {
                Ok(v) => v,
                Err(e) => {
                    self.previews.author_material_previews.error = Some(e.to_string());
                    return Some(outcome("材质完整作者读取失败"));
                }
            };
            if cancelled
                || pending.as_ref() != Some(&reply.key)
                || self.previews.author_material_previews.key.as_ref() != Some(&reply.key)
                || self
                    .session
                    .as_ref()
                    .is_none_or(|s| !std::ptr::addr_eq(s.as_ref(), reply.session.as_ref()))
                || !Arc::ptr_eq(&self.resource_cache, &reply.cache)
            {
                self.start_author_material_preview();
                return Some(outcome("已消费退休材质完整作者回执"));
            }
            match reply.result {
                Ok(input) if reply.parameters => {
                    if !matches!(input.source, MaterialPreviewSource::AuthorParameters(_)) {
                        self.previews.author_material_previews.error =
                            Some("基础作者读取回执来源不匹配".into());
                    } else {
                        self.previews.author_material_previews.parameters = Some(input);
                    }
                }
                Ok(input) => {
                    self.previews.author_material_previews.authorized_assets = match &input.source {
                        MaterialPreviewSource::Author(source) => source
                            .sources()
                            .keys()
                            .map(|v| v.asset)
                            .chain(
                                input
                                    .model
                                    .iter()
                                    .flat_map(|m| {
                                        m.models
                                            .keys()
                                            .chain(m.materials.keys())
                                            .chain(m.textures.keys())
                                    })
                                    .map(|v| v.asset),
                            )
                            .collect::<std::collections::BTreeSet<_>>()
                            .into_iter()
                            .collect::<Vec<_>>()
                            .into(),
                        MaterialPreviewSource::Saved(_)
                        | MaterialPreviewSource::ModelBinding { .. }
                        | MaterialPreviewSource::AuthorParameters(_)
                        | MaterialPreviewSource::Draft { .. } => {
                            self.previews.author_material_previews.error =
                                Some("完整作者读取回执不能安装其它预览来源".into());
                            return Some(outcome("材质作者来源类型已拒绝"));
                        }
                    };
                    self.previews.author_material_previews.input = Some(input);
                    self.previews.author_material_previews.awaiting_validation = true;
                    self.retry_author_material_install();
                }
                Err(e) if e.code() == ProjectSessionErrorCode::Cancelled => {}
                Err(e) if e.code() == ProjectSessionErrorCode::Busy => {
                    // A typed transient never becomes a terminal display error.
                    // Normal workers absorb it with cancellable timed backoff.
                    self.previews.author_material_previews.retries =
                        self.previews.author_material_previews.retries.saturating_add(1);
                }
                Err(e) => {
                    if matches!(
                        e.code(),
                        ProjectSessionErrorCode::PermissionDenied
                            | ProjectSessionErrorCode::RevisionConflict
                            | ProjectSessionErrorCode::InvalidTarget
                            | ProjectSessionErrorCode::NotFound
                    ) {
                        self.previews.author_material_previews.parameters = None;
                    }
                    self.previews.author_material_previews.error = Some(e.to_string());
                }
            }
            self.start_author_material_preview();
            return Some(outcome("材质完整作者来源已更新"));
        }
        // A full candidate may have arrived while its fresh permission query
        // was Busy. Its worker completion already notified the UI in that
        // withheld state; the later Ready/error transition needs its own
        // read-only notification, independent of autosave or another command.
        let was_awaiting = self.previews.author_material_previews.awaiting_validation;
        self.refresh_author_material_preview();
        // Reused inputs still require fresh closure authorization. Busy holds
        // the same sealed candidate and lets the read scheduler drain competing
        // readers; a revoked dependency becomes a terminal, visible error.
        if self.previews.author_material_previews.input.is_some() {
            self.previews.author_material_previews.awaiting_validation = true;
        }
        self.retry_author_material_install();
        self.start_author_material_preview();
        if was_awaiting
            && !self.previews.author_material_previews.awaiting_validation
            && self.previews.author_material_previews.wanted.is_some()
            && (self.previews.author_material_previews.input.is_some()
                || self.previews.author_material_previews.error.is_some())
        {
            return Some(outcome("材质完整作者来源资格已更新"));
        }
        None
    }
}
async fn load_author_material_preview_recovering(
    session: &ProjectSessionHandle,
    key: &Intent,
    context: &OperationContext,
    cache: Arc<editor_resources::resource_cache::ResourceCache>,
    parameters: bool,
) -> Result<Arc<MaterialPreviewInput>, ProjectSessionPortError> {
    loop {
        // Retry actual immutable reads through the shared native/Web timer.
        // No synthetic Busy is used merely to sleep. The helper checks cancel
        // between attempts and caps each sleep at 128 ms; exhaustion starts a
        // new bounded round instead of permanently poisoning this view.
        let result = cell_project::retry_immutable_session_read(
            context,
            "read Material preview source",
            || load_author_material_stage(session, key, context, cache.clone(), parameters),
        )
        .await;
        match result {
            Err(error) if error.code() == ProjectSessionErrorCode::Busy => {}
            result => return result,
        }
    }
}
async fn load_author_material_stage(
    session: &ProjectSessionHandle,
    key: &Intent,
    context: &OperationContext,
    cache: Arc<editor_resources::resource_cache::ResourceCache>,
    parameters: bool,
) -> Result<Arc<MaterialPreviewInput>, ProjectSessionPortError> {
    super::read_tasks::checkpoint(context)?;
    if parameters {
        let body = key.body.upgrade().ok_or_else(|| {
            fail(
                ProjectSessionErrorCode::RevisionConflict,
                "作者正文owner已退休",
            )
        })?;
        let root = scene_editor::AuthorMaterialRootKey {
            project: key.project,
            project_revision: key.revision,
            author_cursor: key.cursor,
            asset: key.asset,
            author_revision: key.author_revision,
            saved_revision: key.saved,
            dirty: key.dirty,
            author_fingerprint: db::BlobId::for_bytes(&body),
        };
        drop(body);
        scene_editor::AuthorMaterialAnchor::load(session.as_ref(), root, context.clone())
            .await
            .map(|anchor| {
                Arc::new(MaterialPreviewInput {
                    source: MaterialPreviewSource::AuthorParameters(anchor),
                    model: None,
                })
            })
    } else {
        load_author_material_preview(session, key, context, cache.clone()).await
    }
}
async fn load_author_material_preview(
    session: &ProjectSessionHandle,
    key: &Intent,
    context: &OperationContext,
    cache: Arc<editor_resources::resource_cache::ResourceCache>,
) -> Result<Arc<MaterialPreviewInput>, ProjectSessionPortError> {
    super::read_tasks::checkpoint(context)?;
    let expected_body = key.body.upgrade().ok_or_else(|| {
        fail(
            ProjectSessionErrorCode::RevisionConflict,
            "作者正文owner已退休",
        )
    })?;
    let expected_fingerprint = db::BlobId::for_bytes(&expected_body);
    drop(expected_body);
    if session.author_cursor()? != key.cursor {
        return Err(fail(
            ProjectSessionErrorCode::RevisionConflict,
            "材质读取cursor改变",
        ));
    }
    let source = freeze_author_material(
        session.as_ref(),
        key.asset,
        key.revision,
        MaterialReadLimits::default(),
        context.clone(),
        Some(cache.clone()),
    )
    .await?;
    if source.key().project != key.project
        || source.key().author_cursor != key.cursor
        || source.key().author_revision != key.author_revision
        || source.key().saved_revision != key.saved
        || source.key().dirty != key.dirty
        || source.key().author_fingerprint != expected_fingerprint
    {
        return Err(fail(
            ProjectSessionErrorCode::RevisionConflict,
            "材质完整作者基线不匹配",
        ));
    }
    let model = if let Some(asset) = key.model {
        let author = session
            .read_author_document(
                cell_project::ProjectAuthorDocumentRequest {
                    project: key.project,
                    asset,
                    expected_project_revision: key.revision,
                    max_bytes: 8 * 1024 * 1024,
                },
                context.clone(),
            )
            .await?;
        if author.document.dirty {
            return Err(fail(
                ProjectSessionErrorCode::Unsupported,
                "所选浮动Model有未保存修改，材质预览不混入旧保存版",
            ));
        }
        let revision = author.saved_revision.ok_or_else(|| {
            fail(
                ProjectSessionErrorCode::Unsupported,
                "所选Model尚未发布，材质预览不可用",
            )
        })?;
        let request = scene_editor::SceneSnapshotRequest {
            project: key.project,
            revision: key.revision,
            limits: scene_editor::SceneSnapshotLimits {
                max_author_bytes: 8 * 1024 * 1024,
                max_descriptor_bytes: (8u64 * 1024 * 1024)
                    .saturating_sub(source.resources().stats.descriptor_bytes_read),
                max_resource_bytes: (64u64 * 1024 * 1024)
                    .saturating_sub(source.resources().stats.unique_resource_bytes),
                max_resources: 128,
                max_blocks: 256,
                ..Default::default()
            },
            context: context.clone(),
        };
        let snapshot = if session.document_session().is_some() {
            document_project::saved_asset_snapshot(
                session.as_ref(),
                ResourceVersion { asset, revision },
                AssetKind::Model,
                request,
                None,
                cell_3d::display::ResourceDemand::GEOMETRY_ONLY,
                Some(cache),
            )
            .await?
        } else {
            scene_editor::AssetResourceSnapshot::load_with_cache(
                session.as_ref(),
                ResourceVersion { asset, revision },
                AssetKind::Model,
                request,
                None,
                cell_3d::display::ResourceDemand::GEOMETRY_ONLY,
                Some(cache),
            )
            .await?
        };
        Some(Arc::new(snapshot))
    } else {
        None
    };
    source
        .reauthorize(session.as_ref(), context.clone())
        .await?;
    if let Some(model) = &model {
        // The user's Model selection is floating. The resource loader receives
        // an exact root, so its current_versions map deliberately omits that
        // root. Recheck both facts explicitly; never rewrite the user's choice
        // as a pin or invent a current_versions entry.
        let catalog = session.current_catalog()?;
        if catalog.project_id != key.project
            || std::iter::once(&model.root)
                .chain(model.current_versions.values())
                .any(|v| {
                    catalog
                        .assets
                        .get(&v.asset)
                        .and_then(|a| a.current_revision)
                        != Some(v.revision)
                })
        {
            return Err(fail(
                ProjectSessionErrorCode::RevisionConflict,
                "所选浮动Model或依赖保存版改变",
            ));
        }
        let author = session
            .read_author_document(
                cell_project::ProjectAuthorDocumentRequest {
                    project: key.project,
                    asset: model.root.asset,
                    expected_project_revision: key.revision,
                    max_bytes: 8 * 1024 * 1024,
                },
                context.clone(),
            )
            .await?;
        if author.document.dirty || author.saved_revision != Some(model.root.revision) {
            return Err(fail(
                ProjectSessionErrorCode::Unsupported,
                "所选Model作者状态改变，不能混入旧保存版几何",
            ));
        }
    }
    super::read_tasks::checkpoint(context)?;
    if session.author_cursor()? != key.cursor {
        return Err(fail(
            ProjectSessionErrorCode::RevisionConflict,
            "材质/Model读取cursor改变",
        ));
    }
    let input = MaterialPreviewInput {
        source: MaterialPreviewSource::Author(source.qualified_source().clone()),
        model,
    };
    input
        .validate()
        .map_err(|e| fail(ProjectSessionErrorCode::InvalidTarget, e))?;
    Ok(Arc::new(input))
}
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "material_author_preview_tests.rs"]
mod tests;
