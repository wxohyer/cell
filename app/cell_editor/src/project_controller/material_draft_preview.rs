//! Disposable complete Material Draft reads. Author state and writes remain in Project.
use super::read_tasks::{ReadLane, ReadTaskControl};
use super::*;
use crate::frozen_resource_input::MaterialReadLimits;
use crate::material_draft_input::{
    FrozenMaterialDraftInput, MaterialDraftInputRequest, derive_material_draft_input,
    freeze_material_draft_input, reuse_material_draft_input_from_author,
};
use asset_preview::material_data::{MaterialPreviewInput, MaterialPreviewSource};
use asset_preview::material_inspector::MaterialDefinitionBaseline;
use asset_preview::material_overlay::{
    MaterialDefinitionPreviewCandidate, MaterialPreviewSourceKind,
};
use scene_editor::{AssetResourceSnapshot, AuthorMaterialRootKey, resource_cache::ResourceCache};
#[cfg(not(target_arch = "wasm32"))]
type SessionWeak = std::sync::Weak<dyn ProjectSessionPort + Send + Sync>;
#[cfg(target_arch = "wasm32")]
type SessionWeak = std::rc::Weak<dyn ProjectSessionPort>;
#[cfg(not(target_arch = "wasm32"))]
fn weak_session(session: &ProjectSessionHandle) -> SessionWeak {
    Arc::downgrade(session)
}
#[cfg(target_arch = "wasm32")]
fn weak_session(session: &ProjectSessionHandle) -> SessionWeak {
    std::rc::Rc::downgrade(session)
}
fn failure(code: ProjectSessionErrorCode, message: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "Material Draft preview", message)
}
fn root(candidate: &MaterialDefinitionPreviewCandidate) -> AuthorMaterialRootKey {
    let b = &candidate.baseline;
    AuthorMaterialRootKey {
        project: b.version.project,
        asset: b.version.asset,
        project_revision: b.version.project_revision,
        author_revision: b.version.author_revision,
        author_cursor: b.author_cursor,
        saved_revision: b.saved_revision,
        dirty: b.dirty,
        author_fingerprint: b.author_fingerprint,
    }
}
fn same_closure(
    a: &MaterialDefinitionPreviewCandidate,
    b: &MaterialDefinitionPreviewCandidate,
) -> bool {
    a.baseline == b.baseline
        && a.options_generation == b.options_generation
        && a.source_key == b.source_key
        && a.definition
            .textures
            .iter()
            .map(|v| (v.texture.asset, v.texture.revision))
            .collect::<std::collections::BTreeSet<_>>()
            == b.definition
                .textures
                .iter()
                .map(|v| (v.texture.asset, v.texture.revision))
                .collect::<std::collections::BTreeSet<_>>()
}
fn same_input(
    a: Option<&Arc<MaterialPreviewInput>>,
    b: Option<&Arc<MaterialPreviewInput>>,
) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}
struct Basis {
    target: cell_semantics::SemanticRef,
    baseline: MaterialDefinitionBaseline,
    options: u64,
    source_key: Option<scene_editor::AuthorMaterialSourceKey>,
    begin: Option<Arc<MaterialPreviewInput>>,
    session: SessionWeak,
    cache: std::sync::Weak<ResourceCache>,
    selection: (Option<AssetId>, u64),
    admitted: bool,
    model_assets: Arc<[AssetId]>,
}
impl Basis {
    fn matches(
        &self,
        c: &MaterialDefinitionPreviewCandidate,
        input: Option<&Arc<MaterialPreviewInput>>,
    ) -> bool {
        self.baseline == c.baseline
            && self.options == c.options_generation
            && self.source_key == c.source_key
            && same_input(self.begin.as_ref(), input)
    }
}
struct Reply {
    candidate: MaterialDefinitionPreviewCandidate,
    session: ProjectSessionHandle,
    cache: Arc<ResourceCache>,
    begin: Option<Arc<MaterialPreviewInput>>,
    result: Result<Arc<FrozenMaterialDraftInput>, ProjectSessionPortError>,
}
pub struct MaterialDraftPreviewReady {
    candidate: MaterialDefinitionPreviewCandidate,
    frozen: Arc<FrozenMaterialDraftInput>,
    begin: Option<Arc<MaterialPreviewInput>>,
}
impl MaterialDraftPreviewReady {
    pub fn candidate(&self) -> &MaterialDefinitionPreviewCandidate {
        &self.candidate
    }
    pub fn frozen(&self) -> &Arc<FrozenMaterialDraftInput> {
        &self.frozen
    }
    pub fn begin_input(&self) -> Option<&Arc<MaterialPreviewInput>> {
        self.begin.as_ref()
    }
    pub fn model(&self) -> Option<&Arc<AssetResourceSnapshot>> {
        self.begin.as_ref().and_then(|input| input.model.as_ref())
    }
}
pub(super) struct MaterialDraftPreviewState {
    tasks: ProjectTaskHost<Reply>,
    read: ReadTaskControl,
    wanted: Option<MaterialDefinitionPreviewCandidate>,
    basis: Option<Result<Basis, String>>,
    pending: Option<MaterialDefinitionPreviewCandidate>,
    input: Option<Arc<FrozenMaterialDraftInput>>,
    ready: Option<Arc<MaterialDraftPreviewReady>>,
    deferred: Option<Reply>,
    deferred_cancel: cell_storage::CancellationToken,
    error: Option<String>,
    retries: u8,
    retry_at: Option<Instant>,
}
impl Default for MaterialDraftPreviewState {
    fn default() -> Self {
        Self {
            tasks: ProjectTaskHost::new(),
            read: Default::default(),
            wanted: None,
            basis: None,
            pending: None,
            input: None,
            ready: None,
            deferred: None,
            deferred_cancel: Default::default(),
            error: None,
            retries: 0,
            retry_at: None,
        }
    }
}
impl MaterialDraftPreviewState {
    pub(super) fn set_host_waker(&self, wake: eui_winit::HostWaker) {
        self.tasks.set_completion_waker(Some(wake));
    }
    pub(super) fn cancel_read(&self) {
        self.read.cancel();
        self.deferred_cancel.cancel();
    }
    pub(super) fn worker_pending(&self) -> bool {
        self.tasks.is_pending()
    }
    pub(super) fn read_in_flight(&self) -> bool {
        self.tasks.is_pending() || self.pending.is_some()
    }
    pub(super) fn is_pending(&self) -> bool {
        self.read_in_flight()
            || self.wanted.is_some() && self.ready.is_none() && self.error.is_none()
    }
    pub(super) fn drain_cancelled_read(&mut self) -> bool {
        // The worker already finished before a deferred authority check. A
        // queued writer may retire this completed receipt without metadata IO.
        if self.deferred.is_some() && self.deferred_cancel.is_cancelled() {
            self.deferred = None;
            self.pending = None;
            self.retry_at = None;
            self.deferred_cancel = Default::default();
            return true;
        }
        if !self.read.is_cancelled() || self.tasks.poll().is_none() {
            return false;
        }
        self.pending = None;
        self.read.finish();
        true
    }
    pub(super) fn reset(&mut self) {
        self.cancel_read();
        self.wanted = None;
        self.basis = None;
        self.input = None;
        self.ready = None;
        self.deferred = None;
        self.error = None;
        self.retries = 0;
        self.retry_at = None;
        if !self.tasks.is_pending() {
            self.pending = None;
            self.read.finish();
        }
    }
}
impl ProjectController {
    #[cfg(test)]
    pub(crate) fn material_draft_preview_state_for_test(&self) -> String {
        let state = &self.previews.material_draft_previews;
        format!(
            "wanted={:?} basis={:?} pending={:?} input={} ready={:?} deferred={} read={} worker={} cancelled={} error={:?} retries={} retry_at={:?} lane={} guard={:?}",
            state.wanted.as_ref().map(|v| (
                v.kind,
                v.generation,
                v.definition.double_sided,
                v.options_generation
            )),
            state.basis.as_ref().map(|v| v
                .as_ref()
                .map(|b| (b.admitted, b.source_key.is_some(), b.begin.is_some()))
                .map_err(String::as_str)),
            state.pending.as_ref().map(|v| (v.kind, v.generation)),
            state.input.is_some(),
            state.ready.as_ref().map(|v| (
                v.candidate.kind,
                v.candidate.generation,
                v.candidate.definition.double_sided
            )),
            state.deferred.is_some(),
            state.read_in_flight(),
            state.worker_pending(),
            state.read.is_cancelled(),
            state.error,
            state.retries,
            state.retry_at,
            self.read_metadata_admitted(ReadLane::DraftMaterial),
            self.guard_material_draft_ready().map_err(|e| e.to_string())
        )
    }
    pub fn clear_material_draft_preview(&mut self) {
        self.previews.material_draft_previews.reset();
    }
    pub fn request_material_draft_preview(
        &mut self,
        candidate: MaterialDefinitionPreviewCandidate,
        begin: Option<Arc<MaterialPreviewInput>>,
    ) -> bool {
        if !matches!(
            candidate.kind,
            MaterialPreviewSourceKind::Draft | MaterialPreviewSourceKind::Submitted
        ) {
            self.clear_material_draft_preview();
            return false;
        }
        if self.previews.material_draft_previews.basis.is_none() {
            let admitted = (|| {
                self.guard_material_draft_candidate(&candidate)?;
                let session = self
                    .session
                    .as_ref()
                    .ok_or_else(|| failure(ProjectSessionErrorCode::NotFound, "项目已关闭"))?;
                match (&candidate.source_key, &begin) {
                    (None, None) => {}
                    (Some(key), Some(input)) if matches!(&input.source,MaterialPreviewSource::Author(proof) if proof.key()==key) =>
                        {}
                    _ => {
                        return Err(failure(
                            ProjectSessionErrorCode::InvalidTarget,
                            "草稿开始时的来源未冻结，不能后来捕获",
                        ));
                    }
                }
                if let Some(input) = &begin {
                    input
                        .validate()
                        .map_err(|e| failure(ProjectSessionErrorCode::InvalidTarget, e))?;
                }
                let model_assets: Arc<[AssetId]> = begin
                    .as_ref()
                    .and_then(|input| input.model.as_ref())
                    .map(|model| {
                        std::iter::once(model.root.asset)
                            .chain(
                                model
                                    .models
                                    .keys()
                                    .chain(model.materials.keys())
                                    .chain(model.textures.keys())
                                    .map(|v| v.asset),
                            )
                            .chain(model.current_versions.keys().copied())
                            .collect::<std::collections::BTreeSet<_>>()
                            .into_iter()
                            .collect::<Vec<_>>()
                            .into()
                    })
                    .unwrap_or_else(|| Arc::from([]));
                Ok(Basis {
                    target: scene_editor::ThreeDResourceAdapter::material_root_ref(
                        candidate.baseline.version.asset,
                    ),
                    baseline: candidate.baseline.clone(),
                    options: candidate.options_generation,
                    source_key: candidate.source_key.clone(),
                    begin: begin.clone(),
                    session: weak_session(session),
                    cache: Arc::downgrade(&self.resource_cache),
                    selection: self
                        .previews.material_previews
                        .author_selection(candidate.baseline.version.asset)
                        .unwrap_or((None, 0)),
                    admitted: false,
                    model_assets,
                })
            })();
            self.previews.material_draft_previews.basis =
                Some(admitted.map_err(|e: ProjectSessionPortError| e.to_string()));
        }
        let matches = self
            .previews.material_draft_previews
            .basis
            .as_ref()
            .is_some_and(|b| {
                b.as_ref()
                    .is_ok_and(|b| b.matches(&candidate, begin.as_ref()))
            });
        if !matches {
            self.previews.material_draft_previews.wanted = Some(candidate);
            self.previews.material_draft_previews.read.cancel();
            self.previews.material_draft_previews.basis =
                Some(Err("草稿开始租约失败，不允许新代次更换来源补资格".into()));
            self.previews.material_draft_previews.ready = None;
            self.previews.material_draft_previews.error =
                Some("完整草稿开始租约已失败或改变，请取消后重新编辑".into());
            return false;
        }
        if self.previews.material_draft_previews.wanted.as_ref() == Some(&candidate) {
            if self.previews.material_draft_previews.ready.is_some()
                && self.read_metadata_admitted(ReadLane::DraftMaterial)
                && let Err(error) = self.guard_material_draft_ready()
                && error.code() != ProjectSessionErrorCode::Busy
            {
                self.previews.material_draft_previews.ready = None;
                self.previews.material_draft_previews.basis = Some(Err(error.to_string()));
                self.previews.material_draft_previews.error = Some(error.to_string());
            }
            return self.start_material_draft_preview();
        }
        let preserve = self
            .previews.material_draft_previews
            .wanted
            .as_ref()
            .is_some_and(|old| same_closure(old, &candidate));
        if !preserve {
            self.previews.material_draft_previews.read.cancel();
            if self.previews.material_draft_previews.deferred.is_some() {
                self.previews.material_draft_previews.pending = None;
                self.previews.material_draft_previews.read.finish();
            }
            self.previews.material_draft_previews.deferred = None;
        }
        self.previews.material_draft_previews.wanted = Some(candidate);
        self.previews.material_draft_previews.ready = None;
        self.previews.material_draft_previews.error = None;
        self.previews.material_draft_previews.retry_at = None;
        self.start_material_draft_preview()
    }
    fn guard_material_draft_candidate(
        &self,
        c: &MaterialDefinitionPreviewCandidate,
    ) -> Result<(), ProjectSessionPortError> {
        let asset = c.baseline.version.asset;
        if self.active_document() != Some((asset, EditorKind::Material))
            || self.material_definition_baseline(asset) != Some(&c.baseline)
            || self.material_definition_options_generation(asset) != Some(c.options_generation)
        {
            return Err(failure(
                ProjectSessionErrorCode::RevisionConflict,
                "完整草稿作者、视图或候选列表已变化",
            ));
        }
        Ok(())
    }
    fn guard_material_draft_basis(
        &self,
        c: &MaterialDefinitionPreviewCandidate,
    ) -> Result<(), ProjectSessionPortError> {
        if self.has_pending_operation() || !self.read_metadata_admitted(ReadLane::DraftMaterial) {
            return Err(failure(
                ProjectSessionErrorCode::Busy,
                "草稿等待原会话读写仲裁",
            ));
        }
        self.guard_material_draft_candidate(c)?;
        let session = self
            .session
            .as_ref()
            .ok_or_else(|| failure(ProjectSessionErrorCode::NotFound, "项目已关闭"))?;
        if session.access_mode()? != ProjectAccessMode::Writable {
            return Err(failure(
                ProjectSessionErrorCode::ReadOnly,
                "草稿编辑权限已变化",
            ));
        }
        let basis = self
            .previews.material_draft_previews
            .basis
            .as_ref()
            .and_then(|b| b.as_ref().ok())
            .ok_or_else(|| failure(ProjectSessionErrorCode::InvalidTarget, "草稿开始租约不可用"))?;
        // This API selects the formal Material root only; it never accepts an
        // arbitrary SemanticRef or treats an AssetId as a generic selector.
        if basis.target
            != scene_editor::ThreeDResourceAdapter::material_root_ref(c.baseline.version.asset)
            || basis.baseline != c.baseline
            || basis.options != c.options_generation
            || basis.source_key != c.source_key
            || !basis.session.ptr_eq(&weak_session(session))
            || !basis.cache.ptr_eq(&Arc::downgrade(&self.resource_cache))
            || basis.selection
                != self
                    .previews.material_previews
                    .author_selection(c.baseline.version.asset)
                    .unwrap_or((None, 0))
        {
            return Err(failure(
                ProjectSessionErrorCode::RevisionConflict,
                "草稿原会话、缓存或模型选择已变化",
            ));
        }
        if !basis.model_assets.is_empty() {
            session.authorize_asset_views(
                c.baseline.version.project,
                &basis.model_assets,
                c.baseline.version.project_revision,
            )?;
        }
        Ok(())
    }
    fn start_material_draft_preview(&mut self) -> bool {
        if self.previews.material_draft_previews.read_in_flight()
            || self.previews.material_draft_previews.deferred.is_some()
            || self.previews.material_draft_previews.ready.is_some()
            || self.previews.material_draft_previews.error.is_some()
            || self
                .previews.material_draft_previews
                .retry_at
                .is_some_and(|at| Instant::now() < at)
            || !self.read_metadata_admitted(ReadLane::DraftMaterial)
        {
            return false;
        }
        let Some(c) = self.previews.material_draft_previews.wanted.clone() else {
            return false;
        };
        if let Err(e) = self.guard_material_draft_basis(&c) {
            if e.code() == ProjectSessionErrorCode::Busy {
                self.wait_material_draft_busy(e);
            } else {
                self.previews.material_draft_previews.error = Some(e.to_string());
            }
            return false;
        }
        let session = self.session.clone().expect("guarded session");
        let cache = self.resource_cache.clone();
        let begin = self
            .previews.material_draft_previews
            .basis
            .as_ref()
            .and_then(|b| b.as_ref().ok())
            .and_then(|b| b.begin.clone());
        if !self
            .previews.material_draft_previews
            .basis
            .as_ref()
            .and_then(|b| b.as_ref().ok())
            .is_some_and(|b| b.admitted)
        {
            if let Some(original) = &begin {
                match self.qualify_author_material_input(c.baseline.version.asset) {
                    Ok(current) if Arc::ptr_eq(&current, original) => {}
                    Err(error) if error.code() == ProjectSessionErrorCode::Busy => {
                        self.wait_material_draft_busy(error);
                        if let Some(message) = self.previews.material_draft_previews.error.clone() {
                            self.previews.material_draft_previews.basis = Some(Err(message));
                        }
                        return false;
                    }
                    _ => {
                        let message =
                            "草稿原完整作者对象未通过当前会话资格，不能换对象补足".to_owned();
                        self.previews.material_draft_previews.basis = Some(Err(message.clone()));
                        self.previews.material_draft_previews.error = Some(message);
                        return false;
                    }
                }
            }
            if let Some(Ok(b)) = &mut self.previews.material_draft_previews.basis {
                b.admitted = true;
            }
        }
        let definition = Arc::new(c.definition.clone());
        let previous = self.previews.material_draft_previews.input.clone();
        let context = OperationContext::default();
        let fast = if let Some(previous) = &previous {
            Some(derive_material_draft_input(
                &session,
                &root(&c),
                definition.clone(),
                &cache,
                previous,
                &context,
            ))
        } else if let Some(input) = &begin {
            match &input.source {
                MaterialPreviewSource::Author(author) => {
                    Some(reuse_material_draft_input_from_author(
                        &session,
                        &root(&c),
                        definition.clone(),
                        &cache,
                        author,
                        &context,
                    ))
                }
                _ => None,
            }
        } else {
            None
        };
        if let Some(result) = fast {
            match result {
                Ok(input) => {
                    let input = Arc::new(input);
                    self.previews.material_draft_previews.input = Some(input.clone());
                    self.previews.material_draft_previews.ready =
                        Some(Arc::new(MaterialDraftPreviewReady {
                            candidate: c,
                            frozen: input,
                            begin,
                        }));
                    return true;
                }
                Err(e) if e.code() == ProjectSessionErrorCode::Unsupported => {}
                Err(e) if e.code() == ProjectSessionErrorCode::Busy => {
                    self.wait_material_draft_busy(e);
                    return false;
                }
                Err(e) => {
                    self.previews.material_draft_previews.error = Some(e.to_string());
                    return false;
                }
            }
        }
        self.previews.material_draft_previews.deferred_cancel = Default::default();
        let context = self
            .previews.material_draft_previews
            .read
            .begin(cell_storage::OperationPriority::Normal)
            .with_budget(256 * 1024 * 1024);
        self.previews.material_draft_previews.pending = Some(c.clone());
        match self
            .previews.material_draft_previews
            .tasks
            .dispatch(move || async move {
                let result = freeze_material_draft_input(
                    &session,
                    MaterialDraftInputRequest {
                        root: root(&c),
                        definition,
                    },
                    MaterialReadLimits::default(),
                    context,
                    cache.clone(),
                    previous.as_deref(),
                )
                .await
                .map(Arc::new);
                Reply {
                    candidate: c,
                    session,
                    cache,
                    begin,
                    result,
                }
            }) {
            Ok(ProjectTaskDispatch::Pending) => true,
            _ => {
                self.previews.material_draft_previews.pending = None;
                self.previews.material_draft_previews.read.finish();
                self.previews.material_draft_previews.error = Some("完整材质草稿读取未启动".into());
                false
            }
        }
    }
    fn wait_material_draft_busy(&mut self, e: ProjectSessionPortError) {
        if self.previews.material_draft_previews.retries < 8 {
            self.previews.material_draft_previews.retries += 1;
            self.previews.material_draft_previews.retry_at =
                Some(Instant::now() + Duration::from_millis(100));
        } else {
            self.previews.material_draft_previews.error = Some(e.to_string());
        }
    }
    pub(super) fn poll_material_draft_preview(&mut self) -> Option<ProjectControllerOutcome> {
        if self.previews.material_draft_previews.deferred.is_some() && self.has_pending_operation() {
            self.previews.material_draft_previews.deferred = None;
            self.previews.material_draft_previews.pending = None;
            return Some(outcome("已结束写入前的草稿资格等待"));
        }
        if self.previews.material_draft_previews.drain_cancelled_read() {
            self.start_material_draft_preview();
            return Some(outcome("已结束旧草稿来源读取"));
        }
        if self
            .previews.material_draft_previews
            .retry_at
            .is_some_and(|at| Instant::now() < at)
        {
            return None;
        }
        let reply = self
            .previews.material_draft_previews
            .deferred
            .take()
            .map(Ok)
            .or_else(|| self.previews.material_draft_previews.tasks.poll());
        if let Some(reply) = reply {
            let pending = self.previews.material_draft_previews.pending.take();
            let cancelled = self.previews.material_draft_previews.read.finish();
            let reply = match reply {
                Ok(reply) => reply,
                Err(e) => {
                    self.previews.material_draft_previews.error = Some(e.to_string());
                    return Some(outcome("完整草稿读取失败"));
                }
            };
            if cancelled || pending.as_ref() != Some(&reply.candidate) {
                self.start_material_draft_preview();
                return Some(outcome("已消费旧草稿回执"));
            }
            let fresh = self
                .session
                .as_ref()
                .is_some_and(|s| std::ptr::addr_eq(s.as_ref(), reply.session.as_ref()))
                && Arc::ptr_eq(&self.resource_cache, &reply.cache);
            let guard = self.guard_material_draft_basis(&reply.candidate);
            if fresh
                && guard
                    .as_ref()
                    .is_err_and(|e| e.code() == ProjectSessionErrorCode::Busy)
            {
                self.wait_material_draft_busy(guard.unwrap_err());
                if self.previews.material_draft_previews.error.is_none() {
                    self.previews.material_draft_previews.pending = Some(reply.candidate.clone());
                    self.previews.material_draft_previews.deferred = Some(reply);
                }
                return Some(outcome("草稿等待当前来源权限再核"));
            }
            if !fresh || guard.is_err() {
                self.previews.material_draft_previews.ready = None;
                self.previews.material_draft_previews.error = Some("草稿原会话或完整基线已变化".into());
                return Some(outcome("草稿旧会话或作者来源已结束"));
            }
            match reply.result {
                Err(e) if e.code() == ProjectSessionErrorCode::Busy => {
                    self.wait_material_draft_busy(e)
                }
                Err(e) => self.previews.material_draft_previews.error = Some(e.to_string()),
                Ok(input) => {
                    let check = input.dependencies().check_current(
                        reply.session.as_ref(),
                        input.anchor(),
                        &OperationContext::default(),
                    );
                    if let Err(e) = check {
                        if e.code() == ProjectSessionErrorCode::Busy {
                            self.wait_material_draft_busy(e);
                            if self.previews.material_draft_previews.error.is_some() {
                                return Some(outcome("草稿依赖核实等待已结束"));
                            }
                            self.previews.material_draft_previews.pending = Some(reply.candidate.clone());
                            self.previews.material_draft_previews.deferred = Some(Reply {
                                candidate: reply.candidate,
                                session: reply.session,
                                cache: reply.cache,
                                begin: reply.begin,
                                result: Ok(input),
                            });
                            return Some(outcome("草稿依赖等待权限核实"));
                        }
                        self.previews.material_draft_previews.error = Some(e.to_string());
                    } else if input.belongs_to_session(&reply.session, &reply.cache)
                        && input.root_key() == &root(&reply.candidate)
                    {
                        self.previews.material_draft_previews.input = Some(input.clone());
                        if self.previews.material_draft_previews.wanted.as_ref() == Some(&reply.candidate) {
                            self.previews.material_draft_previews.ready =
                                Some(Arc::new(MaterialDraftPreviewReady {
                                    candidate: reply.candidate,
                                    frozen: input,
                                    begin: reply.begin,
                                }));
                        }
                    } else {
                        self.previews.material_draft_previews.error =
                            Some("完整草稿输出owner身份已变化".into());
                    }
                }
            }
            self.start_material_draft_preview();
            return Some(outcome("完整草稿来源回执已消费"));
        }
        // Starting after an earlier Busy/lane wait may synchronously derive a
        // real sealed Ready input. There is no worker receipt in that path, so
        // notify the consumer on the actual transition instead of leaving its
        // last unavailable image until some unrelated outcome arrives.
        let had_ready = self.previews.material_draft_previews.ready.is_some();
        let had_error = self.previews.material_draft_previews.error.is_some();
        self.start_material_draft_preview();
        if (!had_ready && self.previews.material_draft_previews.ready.is_some())
            || (!had_error && self.previews.material_draft_previews.error.is_some())
        {
            return Some(outcome("完整草稿来源资格已更新"));
        }
        None
    }
    fn guard_material_draft_ready(&self) -> Result<(), ProjectSessionPortError> {
        let ready = self
            .previews.material_draft_previews
            .ready
            .as_ref()
            .ok_or_else(|| failure(ProjectSessionErrorCode::Busy, "草稿输入尚未完成"))?;
        self.guard_material_draft_basis(&ready.candidate)?;
        let session = self
            .session
            .as_ref()
            .ok_or_else(|| failure(ProjectSessionErrorCode::NotFound, "项目已关闭"))?;
        if !ready
            .frozen
            .belongs_to_session(session, &self.resource_cache)
        {
            return Err(failure(
                ProjectSessionErrorCode::RevisionConflict,
                "草稿输入原会话或缓存已变化",
            ));
        }
        let basis = self
            .previews.material_draft_previews
            .basis
            .as_ref()
            .and_then(|b| b.as_ref().ok())
            .ok_or_else(|| failure(ProjectSessionErrorCode::InvalidTarget, "草稿开始租约已退休"))?;
        if !basis.model_assets.is_empty() {
            session.authorize_asset_views(
                ready.candidate.baseline.version.project,
                &basis.model_assets,
                ready.candidate.baseline.version.project_revision,
            )?;
        }
        ready.frozen.dependencies().check_current(
            session.as_ref(),
            ready.frozen.anchor(),
            &OperationContext::default(),
        )
    }
    pub fn material_draft_preview_input(
        &self,
        asset: AssetId,
    ) -> Option<Arc<MaterialDraftPreviewReady>> {
        if self.has_pending_operation()
            || self.previews.material_draft_previews.read_in_flight()
            || !self.read_metadata_admitted(ReadLane::DraftMaterial)
        {
            return None;
        }
        let ready = self.previews.material_draft_previews.ready.as_ref()?;
        if ready.candidate.baseline.version.asset != asset
            || self.previews.material_draft_previews.wanted.as_ref() != Some(&ready.candidate)
        {
            return None;
        }
        self.guard_material_draft_ready().ok()?;
        Some(ready.clone())
    }
    pub fn material_draft_preview_error(&self, asset: AssetId) -> Option<&str> {
        self.previews.material_draft_previews
            .wanted
            .as_ref()
            .filter(|c| c.baseline.version.asset == asset)?;
        self.previews.material_draft_previews.error.as_deref()
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "material_draft_preview_tests.rs"]
mod tests;
