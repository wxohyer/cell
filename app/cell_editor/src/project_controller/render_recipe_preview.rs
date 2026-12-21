//! Disposable Recipe input reads on the shared Session/cache and existing read admission.
use super::read_tasks::{ReadLane, ReadTaskControl};
use super::*;
use crate::render_recipe_input::{
    FrozenRecipeInput, RecipeEnvironmentProvenance, RecipeInputAuthorKey, RecipeInputRequest,
    derive_recipe_input, freeze_recipe_input,
};
use asset_preview::{render_recipe_data::*, render_recipe_inspector::*};
#[derive(Clone, Debug, PartialEq, Eq)]
struct IntentKey {
    version: RecipeAuthorVersion,
    lease: RecipeViewLease,
    options: u64,
    generation: u64,
    kind: RecipeCandidateKind,
    baseline: RecipePreviewBaseline,
}
struct Wanted {
    key: IntentKey,
    definition: Arc<cell_3d::render_recipe::AuthorRecipeDefinition>,
}
struct Reply {
    key: IntentKey,
    session: ProjectSessionHandle,
    result: Result<Arc<FrozenRecipeInput>, ProjectSessionPortError>,
}
pub(super) struct RecipePreviewState {
    tasks: ProjectTaskHost<Reply>,
    read: ReadTaskControl,
    pending: Option<IntentKey>,
    wanted: Option<Wanted>,
    input: Option<Arc<FrozenRecipeInput>>,
    data: Option<Arc<RecipePreviewData>>,
    error: Option<String>,
    retries: u8,
    busy_log_count: u8,
    #[cfg(test)]
    busy_observations: Vec<String>,
    #[cfg(test)]
    last_retirement: Option<&'static str>,
    retry_at: Option<Instant>,
    deferred: Option<Reply>,
    deferred_cancel: cell_storage::CancellationToken,
}
impl Default for RecipePreviewState {
    fn default() -> Self {
        Self {
            tasks: ProjectTaskHost::new(),
            read: Default::default(),
            pending: None,
            wanted: None,
            input: None,
            data: None,
            error: None,
            retries: 0,
            busy_log_count: 0,
            #[cfg(test)]
            busy_observations: Vec::new(),
            #[cfg(test)]
            last_retirement: None,
            retry_at: None,
            deferred: None,
            deferred_cancel: Default::default(),
        }
    }
}
impl RecipePreviewState {
    pub(super) fn set_host_waker(&self, wake: eui_winit::HostWaker) {
        self.tasks.set_completion_waker(Some(wake));
    }
    pub(super) fn cancel_read(&self) {
        self.deferred_cancel.cancel();
        self.read.cancel();
    }
    pub(super) fn read_in_flight(&self) -> bool {
        self.pending.is_some() || self.tasks.is_pending()
    }
    pub(super) fn worker_pending(&self) -> bool {
        self.tasks.is_pending()
    }
    pub(super) fn is_pending(&self) -> bool {
        self.read_in_flight()
            || self.wanted.is_some() && self.data.is_none() && self.error.is_none()
    }
    pub(super) fn drain_cancelled_read(&mut self) -> bool {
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
    fn retire(&mut self, _reason: &'static str) {
        #[cfg(test)]
        {
            self.last_retirement = Some(_reason);
        }
        if self.deferred.is_some() {
            self.pending = None;
        }
        self.read.cancel();
        self.wanted = None;
        self.data = None;
        self.error = None;
        self.input = None;
        self.deferred = None;
        self.retry_at = None;
    }
}
impl ProjectController {
    pub(super) fn trace_recipe_read_busy(&mut self, stage: &str, error: &ProjectSessionPortError) {
        if error.code() != ProjectSessionErrorCode::Busy
            || self.previews.recipe_previews.busy_log_count >= 32
        {
            return;
        }
        self.previews.recipe_previews.busy_log_count += 1;
        log::debug!(target: "cell_editor::preview_reads", "stage={stage} root_task={} recipe_author={} author_snapshot={} recipe_worker={} recipe_pending={} author_source={} model={} material={} image={} thumbnail={} intent={:?} retry={} active={:?} operation={}",
            self.tasks.is_pending(),self.authoring.render_recipe_author.reading,self.authoring.render_recipe_author.snapshot.is_some(),
            self.previews.recipe_previews.tasks.is_pending(),self.previews.recipe_previews.pending.is_some(),self.previews.author_material_previews.read_in_flight(),
            self.previews.model_previews.read_in_flight(),self.previews.material_previews.read_in_flight(),self.previews.images.read_in_flight(),self.previews.asset_thumbnails.read_in_flight(),
            self.previews.recipe_previews.wanted.as_ref().map(|w| w.key.kind),self.previews.recipe_previews.retries,self.active_document(),error);
    }
    #[cfg(test)]
    pub(crate) fn recipe_preview_statistics(
        &self,
    ) -> Option<crate::render_recipe_input::RecipeInputStatistics> {
        self.previews.recipe_previews
            .input
            .as_ref()
            .map(|input| input.statistics())
    }
    #[cfg(test)]
    pub(crate) fn recipe_preview_diagnostic(&self) -> String {
        format!(
            "retirement={:?},author_key={:?},doc_pr={:?},cached_author={},wanted={:?},pending={:?},deferred={},tasks={},cancel={},input={},data={},error={:?},retries={},active={:?},author_pending={}",
            self.previews.recipe_previews.last_retirement,
            self.authoring.render_recipe_author.key,
            self.document_revision,
            self.active_document()
                .is_some_and(|(asset, _)| self.cached_render_recipe_author(asset).is_some()),
            self.previews.recipe_previews.wanted.as_ref().map(|w| &w.key),
            self.previews.recipe_previews.pending,
            self.previews.recipe_previews.deferred.is_some(),
            self.previews.recipe_previews.tasks.is_pending(),
            self.previews.recipe_previews.deferred_cancel.is_cancelled(),
            self.previews.recipe_previews.input.is_some(),
            self.previews.recipe_previews.data.is_some(),
            self.previews.recipe_previews.error,
            self.previews.recipe_previews.retries,
            self.active_document(),
            self.render_recipe_author_read_requested()
        )
    }
    #[cfg(test)]
    pub(crate) fn recipe_busy_observations(&self) -> &[String] {
        &self.previews.recipe_previews.busy_observations
    }
    #[cfg(test)]
    fn observe_recipe_busy(&mut self, stage: &str) {
        self.previews.recipe_previews.busy_observations.push(format!("stage={stage} active={:?} root={} model={} material={} author_material={} images={} thumbnails={}",self.active_document(),self.tasks.is_pending(),self.previews.model_previews.read_in_flight(),self.previews.material_previews.read_in_flight(),self.previews.author_material_previews.read_in_flight(),self.previews.images.read_in_flight(),self.previews.asset_thumbnails.read_in_flight()));
    }
    pub fn recipe_preview_baseline(&self, asset: AssetId) -> Option<RecipePreviewBaseline> {
        match self.recipe_preview_baseline_state(asset) {
            RecipePreviewBaselineState::Ready(baseline) => Some(baseline),
            _ => None,
        }
    }
    pub fn recipe_preview_baseline_state(&self, asset: AssetId) -> RecipePreviewBaselineState {
        if self.active_document() != Some((asset, EditorKind::RenderRecipe)) {
            return RecipePreviewBaselineState::Unavailable;
        }
        if self.tasks.is_pending()
            || self.external_command_pending
            || self.previews.recipe_previews.worker_pending()
        {
            // Its strict asynchronous reader owns this lane. Querying the same
            // Session here can reject the worker before it returns its receipt.
            return RecipePreviewBaselineState::PendingBusy;
        }
        let live = match self.recipe_read_key(asset) {
            Ok(live) => live,
            Err(error) if error.code() == ProjectSessionErrorCode::Busy => {
                return RecipePreviewBaselineState::PendingBusy;
            }
            Err(_) => return RecipePreviewBaselineState::Unavailable,
        };
        let Some(author) = self.cached_render_recipe_author(asset) else {
            return RecipePreviewBaselineState::Unavailable;
        };
        if self.authoring.render_recipe_author.key.as_ref() != Some(&live) {
            return RecipePreviewBaselineState::Unavailable;
        }
        let Some(hash) = self.authoring.render_recipe_author.author_hash else {
            return RecipePreviewBaselineState::Unavailable;
        };
        RecipePreviewBaselineState::Ready(RecipePreviewBaseline {
            author_cursor: live.cursor,
            saved_revision: author.saved_revision,
            dirty: author.document.dirty,
            content_hash: hash,
        })
    }
    pub(crate) fn set_recipe_preview_candidate(
        &mut self,
        candidate: Option<RecipePreviewCandidate<'_>>,
        options: u64,
    ) {
        let Some(candidate) = candidate else {
            self.previews.recipe_previews.retire("no-candidate");
            return;
        };
        // Own active reader may temporarily hold metadata access; keep its frozen intent to drain.
        let Some(author) = self.cached_render_recipe_author(candidate.version.asset) else {
            self.previews.recipe_previews.retire("no-author-cache");
            return;
        };
        let Some(key) = self.authoring.render_recipe_author.key.as_ref() else {
            return;
        };
        if candidate.lease != key.lease
            || candidate.version.project != author.project
            || candidate.version.project_revision != author.project_revision
            || candidate.version.author_revision != author.document.revision
            || options != self.authoring.render_recipe_author.options_generation
        {
            self.previews.recipe_previews.retire("candidate-author-mismatch");
            return;
        }
        let Some(content_hash) = self.authoring.render_recipe_author.author_hash else {
            return;
        };
        let intent = IntentKey {
            version: candidate.version,
            lease: candidate.lease,
            options,
            generation: candidate.generation,
            kind: candidate.kind,
            baseline: RecipePreviewBaseline {
                author_cursor: key.cursor,
                saved_revision: author.saved_revision,
                dirty: author.document.dirty,
                content_hash,
            },
        };
        if self
            .previews.recipe_previews
            .wanted
            .as_ref()
            .is_some_and(|wanted| wanted.key == intent)
        {
            return;
        }
        self.previews.recipe_previews.read.cancel();
        self.previews.recipe_previews.data = None;
        self.previews.recipe_previews.error = None;
        self.previews.recipe_previews.retries = 0;
        self.previews.recipe_previews.busy_log_count = 0;
        self.previews.recipe_previews.retry_at = None;
        if self.previews.recipe_previews.deferred.is_some() {
            self.previews.recipe_previews.pending = None;
        }
        self.previews.recipe_previews.deferred = None;
        self.previews.recipe_previews.deferred_cancel = Default::default();
        self.previews.recipe_previews.wanted = Some(Wanted {
            key: intent,
            definition: Arc::new(candidate.definition.clone()),
        });
        self.start_recipe_preview();
    }
    pub(crate) fn request_recipe_preview(&mut self, asset: AssetId) -> bool {
        if self
            .previews.recipe_previews
            .wanted
            .as_ref()
            .is_none_or(|wanted| wanted.key.version.asset != asset)
        {
            return false;
        }
        self.start_recipe_preview()
    }
    fn start_recipe_preview(&mut self) -> bool {
        if self.previews.recipe_previews.deferred.is_some()
            || self
                .previews.recipe_previews
                .retry_at
                .is_some_and(|at| Instant::now() < at)
            || self.previews.recipe_previews.read_in_flight()
            || self.previews.recipe_previews.data.is_some()
            || self.previews.recipe_previews.error.is_some()
            || !self.read_metadata_admitted(ReadLane::Recipe)
        {
            return false;
        }
        let Some(wanted) = self.previews.recipe_previews.wanted.as_ref() else {
            return false;
        };
        if self.active_document() != Some((wanted.key.version.asset, EditorKind::RenderRecipe)) {
            self.previews.recipe_previews.retire("inactive");
            return false;
        }
        let Some(session) = self.session.clone() else {
            return false;
        };
        let key = wanted.key.clone();
        let definition = wanted.definition.clone();
        let previous = self.previews.recipe_previews.input.clone();
        let cache = self.resource_cache.clone();
        self.previews.recipe_previews.deferred_cancel = Default::default();
        let context = self
            .previews.recipe_previews
            .read
            .begin(cell_storage::OperationPriority::Normal)
            .with_budget(256 * 1024 * 1024);
        self.previews.recipe_previews.pending = Some(key.clone());
        match self.previews.recipe_previews.tasks.dispatch(move || async move {
            let current_author = RecipeInputAuthorKey {
                project: key.version.project,
                asset: key.version.asset,
                project_revision: key.version.project_revision,
                author_revision: key.version.author_revision,
                author_cursor: key.baseline.author_cursor,
                saved_revision: key.baseline.saved_revision,
                dirty: key.baseline.dirty,
                content_hash: key.baseline.content_hash,
            };
            let fast = previous.as_ref().filter(|previous| {
                previous.author_key() == &current_author
                    && previous.definition().source == definition.source
                    && previous.definition().environment == definition.environment
            });
            let result = if let Some(previous) = fast {
                derive_recipe_input(
                    &session,
                    &current_author,
                    definition,
                    &cache,
                    previous,
                    &context,
                )
                .map(Arc::new)
            } else {
                let request = RecipeInputRequest {
                    project: key.version.project,
                    asset: key.version.asset,
                    project_revision: key.version.project_revision,
                    author_revision: key.version.author_revision,
                    author_cursor: key.baseline.author_cursor,
                    definition: definition.as_ref().clone(),
                };
                freeze_recipe_input(&session, request, context, cache, previous.as_deref())
                    .await
                    .map(Arc::new)
            };
            Reply {
                key,
                session,
                result,
            }
        }) {
            Ok(ProjectTaskDispatch::Pending) => true,
            _ => {
                self.previews.recipe_previews.pending = None;
                self.previews.recipe_previews.read.finish();
                self.previews.recipe_previews.error = Some("配方预览读取无法启动".into());
                false
            }
        }
    }
    pub(super) fn poll_recipe_preview(&mut self) -> Option<ProjectControllerOutcome> {
        if self.previews.recipe_previews.drain_cancelled_read() {
            return Some(outcome("已退休完成读取后的配方待核资格"));
        }
        if self.previews.recipe_previews.deferred.is_some()
            && self
                .previews.recipe_previews
                .retry_at
                .is_some_and(|at| Instant::now() < at)
        {
            return None;
        }
        let deferred = self.previews.recipe_previews.deferred.take();
        if let Some(reply) = deferred
            .map(Ok)
            .or_else(|| self.previews.recipe_previews.tasks.poll())
        {
            let pending = self.previews.recipe_previews.pending.take();
            let cancelled = self.previews.recipe_previews.read.finish();
            let reply = match reply {
                Ok(reply) => reply,
                Err(error) => {
                    self.previews.recipe_previews.error = Some(error.to_string());
                    return Some(outcome("配方预览读取失败"));
                }
            };
            if cancelled
                || pending.as_ref() != Some(&reply.key)
                || self
                    .previews.recipe_previews
                    .wanted
                    .as_ref()
                    .is_none_or(|wanted| wanted.key != reply.key)
            {
                self.start_recipe_preview();
                return Some(outcome("已消费退休配方预览回执"));
            }
            let live_key = match self.recipe_read_key(reply.key.version.asset) {
                Ok(key) => key,
                Err(error) => {
                    if error.code() == ProjectSessionErrorCode::Busy
                        && self.previews.recipe_previews.retries < 8
                    {
                        self.trace_recipe_read_busy("install-author-live", &error);
                        #[cfg(test)]
                        self.observe_recipe_busy("install-author-live");
                        self.previews.recipe_previews.retries += 1;
                        self.previews.recipe_previews.retry_at =
                            Some(Instant::now() + Duration::from_millis(100));
                        self.previews.recipe_previews.pending = Some(reply.key.clone());
                        self.previews.recipe_previews.deferred = Some(reply);
                        return Some(outcome("配方预览等待作者权限gate再核"));
                    }
                    self.previews.recipe_previews.data = None;
                    self.previews.recipe_previews.error = Some(error.to_string());
                    return Some(outcome("配方预览当前资格核实失败"));
                }
            };
            let valid = self
                .session
                .as_ref()
                .is_some_and(|session| std::ptr::addr_eq(session.as_ref(), reply.session.as_ref()))
                && self.active_document()
                    == Some((reply.key.version.asset, EditorKind::RenderRecipe))
                && self.authoring.render_recipe_author.key.as_ref() == Some(&live_key)
                && self
                    .cached_render_recipe_author(reply.key.version.asset)
                    .is_some_and(|author| {
                        author.saved_revision == reply.key.baseline.saved_revision
                            && author.document.dirty == reply.key.baseline.dirty
                    })
                && live_key.cursor == reply.key.baseline.author_cursor
                && self.authoring.render_recipe_author.author_hash == Some(reply.key.baseline.content_hash)
                && self.authoring.render_recipe_author.lease == Some(reply.key.lease);
            if !valid {
                self.previews.recipe_previews.data = None;
                self.previews.recipe_previews.error = Some("配方预览来源或权限已改变".into());
                return Some(outcome("配方预览资格已退休"));
            }
            match reply.result {
                Err(error)
                    if matches!(
                        error.code(),
                        ProjectSessionErrorCode::Busy | ProjectSessionErrorCode::Cancelled
                    ) && self.previews.recipe_previews.retries < 8 =>
                {
                    self.trace_recipe_read_busy("freeze-result", &error);
                    #[cfg(test)]
                    self.observe_recipe_busy("freeze-result");
                    self.previews.recipe_previews.retries += 1;
                    self.previews.recipe_previews.retry_at =
                        Some(Instant::now() + Duration::from_millis(100));
                }
                Err(error) => self.previews.recipe_previews.error = Some(error.to_string()),
                Ok(input) => {
                    let check = reply.session.authorize_asset_views(
                        reply.key.version.project,
                        input.view_asset_ids(),
                        reply.key.version.project_revision,
                    );
                    if check
                        .as_ref()
                        .is_err_and(|error| error.code() == ProjectSessionErrorCode::Busy)
                        && self.previews.recipe_previews.retries < 8
                    {
                        if let Err(error) = &check {
                            self.trace_recipe_read_busy("install-closure-authority", error);
                        }
                        #[cfg(test)]
                        self.observe_recipe_busy("install-closure-authority");
                        self.previews.recipe_previews.retries += 1;
                        self.previews.recipe_previews.retry_at =
                            Some(Instant::now() + Duration::from_millis(100));
                        self.previews.recipe_previews.pending = Some(reply.key.clone());
                        self.previews.recipe_previews.deferred = Some(Reply {
                            key: reply.key,
                            session: reply.session,
                            result: Ok(input),
                        });
                        return Some(outcome("配方预览等待完整依赖权限gate再核"));
                    }
                    if !input.belongs_to_session(&reply.session) || check.is_err() {
                        self.previews.recipe_previews.error = Some("配方资源资格或权限已退休".into());
                        return Some(outcome("配方预览依赖读取已退休"));
                    }
                    let a = input.author_key();
                    if a.author_revision != reply.key.version.author_revision
                        || a.author_cursor != reply.key.baseline.author_cursor
                        || a.content_hash != reply.key.baseline.content_hash
                        || a.saved_revision != reply.key.baseline.saved_revision
                        || a.dirty != reply.key.baseline.dirty
                    {
                        self.previews.recipe_previews.error = Some("作者基线在读取期间已改变".into());
                        return Some(outcome("配方作者预览已退休"));
                    }
                    let environment = match input.environment_provenance() {
                        RecipeEnvironmentProvenance::Black => RecipePreviewEnvironmentKey::Black,
                        RecipeEnvironmentProvenance::BuiltinNeutral => {
                            RecipePreviewEnvironmentKey::BuiltinNeutral
                        }
                        RecipeEnvironmentProvenance::Texture {
                            version,
                            content_hash,
                            mip_fingerprint,
                        } => RecipePreviewEnvironmentKey::Texture {
                            version: *version,
                            content_hash: *content_hash,
                            mip_fingerprint: *mip_fingerprint,
                        },
                    };
                    let key = RecipePreviewKey {
                        version: reply.key.version,
                        lease: reply.key.lease,
                        options_generation: reply.key.options,
                        candidate_generation: reply.key.generation,
                        kind: reply.key.kind,
                        baseline: reply.key.baseline,
                        model: input.model().root,
                        environment,
                    };
                    let data = RecipePreviewData::new(
                        key,
                        input.definition_owner().clone(),
                        input.model().clone(),
                        input.environment_snapshot().cloned(),
                        input.prepared_environment().clone(),
                    );
                    match data {
                        Ok(data) => {
                            let capability = data.capability();
                            if !capability.ready() {
                                self.previews.recipe_previews.error = Some(capability.text());
                            } else if let Err(error) = input.raster_capability() {
                                self.previews.recipe_previews.error = Some(error.to_string());
                            } else {
                                self.previews.recipe_previews.data = Some(Arc::new(data));
                            }
                            self.previews.recipe_previews.input = Some(input);
                        }
                        Err(error) => self.previews.recipe_previews.error = Some(error),
                    }
                }
            }
            self.start_recipe_preview();
            return Some(outcome("配方预览读取已消费"));
        }
        self.start_recipe_preview();
        None
    }
    /// Trace preparation consumes the same qualified read result. It never pairs a late input
    /// with a newer wanted candidate or treats the frozen asset list as current permission.
    #[cfg(feature = "pathtrace")]
    pub(super) fn recipe_trace_frozen_input(
        &self,
        asset: AssetId,
    ) -> Result<Option<(RecipePreviewKey, Arc<FrozenRecipeInput>)>, ProjectSessionPortError> {
        let Some(wanted) = self
            .previews.recipe_previews
            .wanted
            .as_ref()
            .filter(|w| w.key.version.asset == asset)
        else {
            return Ok(None);
        };
        let baseline = match self.recipe_preview_baseline_state(asset) {
            RecipePreviewBaselineState::Ready(baseline) => baseline,
            RecipePreviewBaselineState::PendingBusy => {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "recipe trace source",
                    "Recipe baseline is temporarily pending",
                ));
            }
            RecipePreviewBaselineState::Unavailable => return Ok(None),
        };
        let Some(input) = self.previews.recipe_previews.input.as_ref() else {
            return Ok(None);
        };
        let Some(session) = self.session.as_ref() else {
            return Ok(None);
        };
        let author = input.author_key();
        if !input.belongs_to_session(session)
            || self.authoring.render_recipe_author.lease != Some(wanted.key.lease)
            || wanted.key.lease.session_generation != self.session_binding_generation
            || wanted.key.options != self.authoring.render_recipe_author.options_generation
            || wanted.key.baseline != baseline
            || author.project != wanted.key.version.project
            || author.asset != wanted.key.version.asset
            || author.project_revision != wanted.key.version.project_revision
            || author.author_revision != wanted.key.version.author_revision
            || author.author_cursor != baseline.author_cursor
            || author.saved_revision != baseline.saved_revision
            || author.dirty != baseline.dirty
            || author.content_hash != baseline.content_hash
            || input.definition() != wanted.definition.as_ref()
            || input.definition().settings.camera.origin.map(f64::to_bits)
                != wanted.definition.settings.camera.origin.map(f64::to_bits)
        {
            return Ok(None);
        }
        session.authorize_asset_views(
            author.project,
            input.view_asset_ids(),
            author.project_revision,
        )?;
        let environment = match input.environment_provenance() {
            RecipeEnvironmentProvenance::Black => RecipePreviewEnvironmentKey::Black,
            RecipeEnvironmentProvenance::BuiltinNeutral => {
                RecipePreviewEnvironmentKey::BuiltinNeutral
            }
            RecipeEnvironmentProvenance::Texture {
                version,
                content_hash,
                mip_fingerprint,
            } => RecipePreviewEnvironmentKey::Texture {
                version: *version,
                content_hash: *content_hash,
                mip_fingerprint: *mip_fingerprint,
            },
        };
        Ok(Some((
            RecipePreviewKey {
                baseline,
                version: wanted.key.version,
                lease: wanted.key.lease,
                options_generation: wanted.key.options,
                candidate_generation: wanted.key.generation,
                kind: wanted.key.kind,
                model: input.model().root,
                environment,
            },
            input.clone(),
        )))
    }
    pub(crate) fn recipe_preview_data(&self, asset: AssetId) -> Option<Arc<RecipePreviewData>> {
        let data = self.previews.recipe_previews.data.as_ref()?;
        if data.key().version.asset != asset
            || self.recipe_preview_baseline(asset).as_ref() != Some(&data.key().baseline)
        {
            return None;
        }
        let input = self.previews.recipe_previews.input.as_ref()?;
        let session = self.session.as_ref()?;
        session
            .authorize_asset_views(
                data.key().version.project,
                input.view_asset_ids(),
                data.key().version.project_revision,
            )
            .ok()?;
        Some(data.clone())
    }
    pub(crate) fn recipe_preview_error(&self, asset: AssetId) -> Option<&str> {
        self.previews.recipe_previews
            .wanted
            .as_ref()
            .filter(|wanted| wanted.key.version.asset == asset)?;
        self.previews.recipe_previews.error.as_deref()
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod controlled_busy_tests {
    use super::*;
    use cell_project::*;
    use std::sync::atomic::{AtomicU8, AtomicUsize};
    /// Only metadata transport status is injected. Baseline bodies and authorization
    /// are delegated to the same real Session; no author projection is fabricated.
    struct GatePort {
        inner: ProjectSessionHandle,
        mode: AtomicU8,
        explorer_reads: AtomicUsize,
    }
    impl ProjectSessionQueryPort for GatePort {
        fn manifest(&self) -> &db::ProjectManifest {
            self.inner.manifest()
        }
        fn current_explorer_snapshot(
            &self,
        ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
            let count = self.explorer_reads.fetch_add(1, Ordering::SeqCst);
            if self.mode.load(Ordering::SeqCst) == 1
                || self.mode.load(Ordering::SeqCst) == 3 && count > 0
            {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "controlled metadata gate",
                    "operation holds session",
                ));
            }
            self.inner.current_explorer_snapshot()
        }
        fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
            self.inner.current_catalog()
        }
        fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
            self.inner.history_state()
        }
        fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
            self.inner.author_cursor()
        }
        fn authorize_asset_views(
            &self,
            project: ProjectId,
            assets: &[AssetId],
            revision: ProjectRevision,
        ) -> Result<(), ProjectSessionPortError> {
            if self.mode.load(Ordering::SeqCst) == 2 {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::PermissionDenied,
                    "controlled permission transport",
                    "revoked",
                ));
            }
            self.inner.authorize_asset_views(project, assets, revision)
        }
    }
    impl ProjectSessionAdapterPort for GatePort {
        fn register_domain_adapter(
            &self,
            adapter: Arc<dyn ProjectDomainAdapter>,
        ) -> Result<(), ProjectSessionPortError> {
            self.inner.register_domain_adapter(adapter)
        }
        fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
            self.inner.registered_domain_adapter_count()
        }
        fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
            self.inner.registered_domain_names()
        }
    }
    impl ProjectSessionCommandPort for GatePort {
        fn execute_command<'a>(
            &'a self,
            command: ProjectCommand,
            label: String,
        ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
            self.inner.execute_command(command, label)
        }
    }
    impl ProjectSessionExternalPort for GatePort {
        fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
            self.inner.reload_external_changes()
        }
    }
    #[test]
    fn recipe_author_success_adopts_verified_view_revision_without_saved_reader() {
        let (_dir, mut controller, asset) =
            super::super::tests::render_recipe_author_tests::fixture("RecipeAuthorViewRevision");
        let session = controller.session.clone().unwrap();
        let history = session.history_state().unwrap();
        let expected =
            ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
        controller.document_revision = None; // Retired view projection, never a Project mutation.
        controller.invalidate_render_recipe_author_projection();
        super::super::tests::render_recipe_author_tests::read(&mut controller, asset);
        assert_eq!(controller.document_revision, Some(expected));
        assert!(controller.cached_render_recipe_author(asset).is_some());
        assert!(matches!(
            controller.recipe_preview_baseline_state(asset),
            RecipePreviewBaselineState::Ready(_)
        ));
        assert_eq!(session.history_state().unwrap(), history);
        assert!(!controller.previews.material_previews.read_in_flight());
    }
    #[test]
    fn recipe_root_task_pending_queries_zero_and_completed_healthy_baseline_recovers() {
        let (_dir, mut controller, asset) =
            super::super::tests::render_recipe_author_tests::fixture("RecipeRootPendingQueries");
        let baseline = controller.recipe_preview_baseline(asset).unwrap();
        let frame = controller.render_recipe_author_frame(asset).unwrap();
        let lease = frame.lease;
        assert!(frame.writable);
        let gate = Arc::new(GatePort {
            inner: controller.session.clone().unwrap(),
            mode: AtomicU8::new(1),
            explorer_reads: AtomicUsize::new(0),
        });
        controller.session = Some(gate.clone());
        let release = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_release = release.clone();
        controller.dispatch_task(
            move || async move {
                while !worker_release.load(Ordering::Acquire) {
                    std::thread::yield_now();
                }
                ProjectTaskEvent::Failed(ProjectTaskFailure::Session(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Unsupported,
                    "controlled root completion",
                    "no author write",
                )))
            },
            "controlled root worker pending".into(),
        );
        assert!(controller.tasks.is_pending());
        // dispatch_task samples access before launching the root worker. Count
        // only the pending-frame interval, not that legitimate pre-dispatch read.
        gate.explorer_reads.store(0, Ordering::SeqCst);
        // Force the initial/retry case: no author projection exists yet, but the
        // frozen read key and display mode belong to this real session.
        let author = controller.authoring.render_recipe_author.snapshot.take().unwrap();
        for _ in 0..32 {
            controller.request_render_recipe_author(Some(asset), lease);
            let frame = controller.render_recipe_author_frame(asset).unwrap();
            assert!(frame.author.is_none());
            assert!(frame.pending);
            assert!(frame.writable);
            assert_eq!(
                controller.recipe_preview_baseline_state(asset),
                RecipePreviewBaselineState::PendingBusy
            );
        }
        assert_eq!(gate.explorer_reads.load(Ordering::SeqCst), 0);
        controller.authoring.render_recipe_author.snapshot = Some(author);
        release.store(true, Ordering::Release);
        let deadline = Instant::now() + Duration::from_secs(10);
        while controller.tasks.is_pending() {
            controller.poll_async();
            assert!(
                Instant::now() < deadline,
                "controlled root completion did not drain"
            );
            std::thread::yield_now();
        }
        gate.mode.store(0, Ordering::SeqCst);
        assert_eq!(
            controller.recipe_preview_baseline_state(asset),
            RecipePreviewBaselineState::Ready(baseline)
        );
        assert!(
            controller
                .render_recipe_author_frame(asset)
                .unwrap()
                .writable
        );
        assert!(
            gate.explorer_reads.load(Ordering::SeqCst) > 0,
            "completed healthy frame checks real authority again"
        );
    }
    #[test]
    fn material_source_refresh_during_pending_command_does_not_query_session() {
        let (_dir, mut controller, asset) =
            super::super::tests::material_author_tests::fixture("MaterialSourcePendingGate");
        let gate = Arc::new(GatePort {
            inner: controller.session.clone().unwrap(),
            mode: AtomicU8::new(1),
            explorer_reads: AtomicUsize::new(0),
        });
        controller.session = Some(gate.clone());
        // Existing external command intent shares the same root admission predicate;
        // this is a view/task gate injection, not a fabricated author or permission.
        controller.external_command_pending = true;
        assert!(!controller.request_author_material_preview(asset));
        assert!(controller.author_material_preview_input(asset).is_none());
        assert_eq!(gate.explorer_reads.load(Ordering::SeqCst), 0);
        assert!(!controller.previews.author_material_previews.worker_pending());
        controller.external_command_pending = false;
    }
    #[test]
    fn inactive_author_lanes_do_not_query_the_active_session() {
        let (_dir, mut controller, asset) =
            super::super::tests::render_recipe_author_tests::fixture("RecipeNoInactiveReads");
        let lease = controller.render_recipe_author_frame(asset).unwrap().lease;
        let gate = Arc::new(GatePort {
            inner: controller.session.clone().unwrap(),
            mode: AtomicU8::new(1),
            explorer_reads: AtomicUsize::new(0),
        });
        controller.session = Some(gate.clone());
        controller.request_material_author(None);
        assert_eq!(
            gate.explorer_reads.load(Ordering::SeqCst),
            0,
            "inactive Material author must not query access mode in active Recipe frame"
        );
        assert!(controller.cached_render_recipe_author(asset).is_some());
        controller.request_render_recipe_author(None, lease);
        assert_eq!(
            gate.explorer_reads.load(Ordering::SeqCst),
            0,
            "inactive Recipe author must not query access mode in Material frame"
        );
        assert!(controller.cached_render_recipe_author(asset).is_none());
    }
    #[test]
    fn recipe_preview_controlled_busy_preserves_intent_and_install_checks_live_key_once() {
        let (_dir, mut controller, asset) =
            super::super::tests::render_recipe_author_tests::fixture("RecipeControlledBusy");
        let request =
            super::super::tests::render_recipe_author_tests::request(&controller, asset, 1.);
        let baseline = controller.recipe_preview_baseline(asset).unwrap();
        let gate = Arc::new(GatePort {
            inner: controller.session.clone().unwrap(),
            mode: AtomicU8::new(0),
            explorer_reads: AtomicUsize::new(0),
        });
        controller.session = Some(gate.clone());
        assert_eq!(
            controller.recipe_preview_baseline_state(asset),
            RecipePreviewBaselineState::Ready(baseline.clone())
        );
        let key = IntentKey {
            version: request.version,
            lease: request.lease,
            options: request.options_generation,
            generation: 77,
            kind: RecipeCandidateKind::Draft,
            baseline: baseline.clone(),
        };
        controller.previews.recipe_previews.wanted = Some(Wanted {
            key: key.clone(),
            definition: Arc::new(request.definition),
        });
        controller.previews.recipe_previews.pending = Some(key.clone());
        controller.previews.recipe_previews.deferred_cancel = Default::default();
        controller.previews.recipe_previews.deferred = Some(Reply {
            key: key.clone(),
            session: gate.clone(),
            result: Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Unsupported,
                "controlled completed result",
                "intent reached result after live authority",
            )),
        });
        gate.mode.store(1, Ordering::SeqCst);
        assert_eq!(
            controller.recipe_preview_baseline_state(asset),
            RecipePreviewBaselineState::PendingBusy
        );
        controller.poll_recipe_preview();
        assert!(controller.previews.recipe_previews.deferred.is_some());
        assert_eq!(controller.previews.recipe_previews.wanted.as_ref().unwrap().key, key);
        assert_eq!(controller.previews.recipe_previews.retries, 1);
        assert!(controller.previews.recipe_previews.error.is_none());
        // A second metadata read would be Busy. Installation must use its first successful
        // live key and the independently cached complete baseline, never a second .ok()?.
        gate.explorer_reads.store(0, Ordering::SeqCst);
        gate.mode.store(3, Ordering::SeqCst);
        controller.previews.recipe_previews.retry_at = None;
        controller.poll_recipe_preview();
        assert_eq!(gate.explorer_reads.load(Ordering::SeqCst), 1);
        assert!(
            controller
                .previews.recipe_previews
                .error
                .as_deref()
                .unwrap()
                .contains("controlled completed result")
        );
        assert!(controller.previews.recipe_previews.deferred.is_none());
        gate.mode.store(0, Ordering::SeqCst);
        assert_eq!(
            controller.recipe_preview_baseline_state(asset),
            RecipePreviewBaselineState::Ready(baseline)
        );
        gate.mode.store(2, Ordering::SeqCst);
        assert_eq!(
            controller.recipe_preview_baseline_state(asset),
            RecipePreviewBaselineState::Unavailable
        );
        assert!(controller.recipe_preview_data(asset).is_none());
        let definition = controller
            .previews.recipe_previews
            .wanted
            .as_ref()
            .unwrap()
            .definition
            .clone();
        controller.previews.recipe_previews.cancel_read();
        assert!(controller.previews.recipe_previews.deferred_cancel.is_cancelled());
        controller.set_recipe_preview_candidate(
            Some(RecipePreviewCandidate {
                version: key.version,
                lease: key.lease,
                generation: 78,
                kind: RecipeCandidateKind::Draft,
                definition: &definition,
            }),
            key.options,
        );
        assert!(!controller.previews.recipe_previews.deferred_cancel.is_cancelled());
        let deadline = Instant::now() + Duration::from_secs(10);
        while controller.previews.recipe_previews.read_in_flight() {
            controller.poll_recipe_preview();
            assert!(Instant::now() < deadline, "controlled read did not drain");
            std::thread::yield_now();
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "render_recipe_preview_busy_tests.rs"]
mod worker_busy_tests;
