//! Disposable CPU preparation of the existing qualified Recipe input.
//! This task never owns Session IO admission or a Project command.
use super::read_tasks::ReadTaskControl;
use super::*;
use crate::{
    render_recipe_input::FrozenRecipeInput,
    trace_recipe_input::{
        TraceRecipeBudget, TraceRecipeInput, build_trace_recipe_input, derive_trace_recipe_input,
    },
};
use asset_preview::{
    render_recipe_data::RecipePreviewKey, trace_recipe_data::TraceRecipePreviewData,
};
use std::mem::size_of;

#[derive(Clone)]
struct Stamp {
    key: RecipePreviewKey,
    source: Arc<FrozenRecipeInput>,
    session: ProjectSessionHandle,
}
struct Reply {
    stamp: Stamp,
    budget_generation: u64,
    result: Result<(Arc<TraceRecipeInput>, Arc<TraceRecipePreviewData>), String>,
}
pub(super) struct TraceRecipeState {
    tasks: ProjectTaskHost<Reply>,
    control: ReadTaskControl,
    wanted: Option<AssetId>,
    pending: Option<Stamp>,
    deferred: Option<Reply>,
    deferred_cancel: cell_storage::CancellationToken,
    retry_at: Option<Instant>,
    retries: u8,
    attempted: Option<Stamp>,
    previous: Option<Arc<TraceRecipeInput>>,
    previous_owned_upper: Option<u64>,
    data: Option<Arc<TraceRecipePreviewData>>,
    error: Option<String>,
    external_cpu_bytes: u64,
    awaiting_source: bool,
    admission_upper: Option<u64>,
    budget_error: Option<String>,
    budget_generation: u64,
    cancelled_for_budget: bool,
    #[cfg(test)]
    dispatch_count: u64,
}
impl Default for TraceRecipeState {
    fn default() -> Self {
        Self {
            tasks: ProjectTaskHost::new(),
            control: Default::default(),
            wanted: None,
            pending: None,
            deferred: None,
            deferred_cancel: Default::default(),
            retry_at: None,
            retries: 0,
            attempted: None,
            previous: None,
            previous_owned_upper: None,
            data: None,
            error: None,
            external_cpu_bytes: 0,
            awaiting_source: false,
            admission_upper: None,
            budget_error: None,
            budget_generation: 0,
            cancelled_for_budget: false,
            #[cfg(test)]
            dispatch_count: 0,
        }
    }
}
impl TraceRecipeState {
    pub(super) fn set_host_waker(&self, wake: eui_winit::HostWaker) {
        self.tasks.set_completion_waker(Some(wake));
    }
    pub(super) fn is_pending(&self) -> bool {
        self.tasks.is_pending()
            || self.deferred.is_some()
            || self.wanted.is_some()
                && self.error.is_none()
                && self.budget_error.is_none()
                && self.retry_at.is_some()
            || self.wanted.is_some()
                && self.data.is_none()
                && self.error.is_none()
                && self.budget_error.is_none()
                && !self.awaiting_source
    }
    pub(super) fn cancel_work(&self) {
        self.control.cancel();
        self.deferred_cancel.cancel();
    }
    fn cancel_retained_work(&mut self) {
        self.cancel_work();
        if self.deferred.take().is_some() {
            self.pending = None;
        }
        self.retry_at = None;
        self.retries = 0;
    }
    pub(super) fn clear(&mut self) {
        self.cancel_retained_work();
        self.wanted = None;
        self.attempted = None;
        self.previous = None;
        self.previous_owned_upper = None;
        self.data = None;
        self.error = None;
        self.awaiting_source = false;
        self.admission_upper = None;
        self.budget_error = None;
        self.cancelled_for_budget = false;
        // Keep a running TaskHost/pending stamp until its completion is consumed.
    }
}
fn admit_current_owned(owned: u64, external: u64) -> Result<u64, String> {
    let upper = owned
        .checked_add(external)
        .ok_or("Trace current CPU budget residency overflow")?;
    if upper > 512 * 1024 * 1024 {
        return Err("Trace current CPU budget exceeds 512 MiB".into());
    }
    Ok(upper)
}
impl TraceRecipeState {
    fn readmit(&mut self, owned: u64) {
        match admit_current_owned(owned, self.external_cpu_bytes) {
            Ok(upper) => {
                self.admission_upper = Some(upper);
                self.budget_error = None;
            }
            Err(error) => {
                self.admission_upper = None;
                self.budget_error = Some(error);
            }
        }
    }
}
fn same_session(a: &ProjectSessionHandle, b: &ProjectSessionHandle) -> bool {
    std::ptr::addr_eq(a.as_ref(), b.as_ref())
}
fn same_stamp(a: &Stamp, b: &Stamp) -> bool {
    a.key == b.key && Arc::ptr_eq(&a.source, &b.source) && same_session(&a.session, &b.session)
}
fn same_phase_source(a: &FrozenRecipeInput, b: &FrozenRecipeInput) -> bool {
    a.author_key() == b.author_key()
        && Arc::ptr_eq(a.model(), b.model())
        && match (a.environment_snapshot(), b.environment_snapshot()) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
        && Arc::ptr_eq(a.prepared_environment(), b.prepared_environment())
        && a.environment_provenance() == b.environment_provenance()
        && a.definition().source == b.definition().source
        && a.definition().environment == b.definition().environment
        && a.definition().settings.stage == b.definition().settings.stage
        && a.definition().settings.lighting == b.definition().settings.lighting
}
fn old_trace_upper(previous: Option<&TraceRecipeInput>) -> Result<u64, String> {
    let Some(previous) = previous else {
        return Ok(0);
    };
    let stats = previous.statistics();
    // Each factory peak is A_i + caller O, so max(A_i+O)-O=max(A_i).
    // This only removes borrowed caller residency, never owned source/proof bytes.
    let own = stats
        .managed_peak_bytes
        .checked_sub(stats.additional_old_trace_bytes)
        .ok_or("Trace previous CPU residency accounting is inconsistent")?;
    own.checked_add(size_of::<TraceRecipePreviewData>() as u64)
        .and_then(|n| n.checked_add(4 * size_of::<usize>() as u64))
        .ok_or_else(|| "Trace previous CPU residency overflow".into())
}
impl ProjectController {
    #[cfg(test)]
    pub(crate) fn trace_recipe_preview_diagnostic(&self) -> String {
        format!(
            "wanted={:?},pending={:?},attempted={:?},data={:?},task={},deferred={},await_source={},retry_ms={:?},work={},generation={},external={},admission={:?},error={:?},budget_error={:?}",
            self.previews.recipe_traces.wanted,
            self.previews.recipe_traces.pending.as_ref().map(|s| &s.key),
            self.previews.recipe_traces.attempted.as_ref().map(|s| &s.key),
            self.previews.recipe_traces.data.as_ref().map(|d| d.key()),
            self.previews.recipe_traces.tasks.is_pending(),
            self.previews.recipe_traces.deferred.is_some(),
            self.previews.recipe_traces.awaiting_source,
            self.previews.recipe_traces
                .retry_at
                .map(|at| at.saturating_duration_since(Instant::now()).as_millis()),
            self.previews.recipe_traces.is_pending(),
            self.previews.recipe_traces.budget_generation,
            self.previews.recipe_traces.external_cpu_bytes,
            self.previews.recipe_traces.admission_upper,
            self.previews.recipe_traces.error,
            self.previews.recipe_traces.budget_error
        )
    }
    pub(crate) fn request_trace_recipe_preview(&mut self, asset: AssetId) -> bool {
        if self.active_document() != Some((asset, EditorKind::RenderRecipe))
            || self.has_pending_operation()
        {
            self.previews.recipe_traces.clear();
            return false;
        }
        if self.previews.recipe_traces.wanted != Some(asset) {
            self.previews.recipe_traces.clear();
            self.previews.recipe_traces.wanted = Some(asset);
        }
        self.start_trace_recipe_preview()
    }
    pub(crate) fn clear_trace_recipe_preview(&mut self) {
        self.previews.recipe_traces.clear();
    }
    pub(crate) fn clear_trace_recipe_preview_for_asset(&mut self, asset: AssetId) {
        if self.previews.recipe_traces.wanted == Some(asset) {
            self.clear_trace_recipe_preview();
        }
    }
    /// Actual extra CPU owners outside this lane (e.g. retained GPU job inputs).
    /// CPU-only callers have none. Re-admission changes no immutable input identity.
    pub(crate) fn set_trace_recipe_external_cpu_bytes(&mut self, bytes: u64) {
        if self.previews.recipe_traces.external_cpu_bytes == bytes {
            return;
        }
        self.previews.recipe_traces.external_cpu_bytes = bytes;
        let Some(generation) = self.previews.recipe_traces.budget_generation.checked_add(1) else {
            self.previews.recipe_traces.budget_error = Some("Trace CPU budget generation overflow".into());
            self.previews.recipe_traces.admission_upper = None;
            self.previews.recipe_traces.cancel_work();
            return;
        };
        self.previews.recipe_traces.budget_generation = generation;
        if let Some(data) = self.previews.recipe_traces.data.as_ref() {
            self.previews.recipe_traces
                .readmit(data.retained_owned_cpu_upper_bytes());
            return;
        }
        if let Some(Reply {
            result: Ok((_, data)),
            ..
        }) = self.previews.recipe_traces.deferred.as_ref()
        {
            self.previews.recipe_traces
                .readmit(data.retained_owned_cpu_upper_bytes());
            return;
        }
        self.previews.recipe_traces
            .readmit(self.previews.recipe_traces.previous_owned_upper.unwrap_or(0));
        if self.previews.recipe_traces.tasks.is_pending() {
            self.previews.recipe_traces.control.cancel();
            self.previews.recipe_traces.cancelled_for_budget = true;
        }
    }
    fn current_trace_stamp(
        &self,
        asset: AssetId,
    ) -> Result<Option<Stamp>, ProjectSessionPortError> {
        let Some((key, source)) = self.recipe_trace_frozen_input(asset)? else {
            return Ok(None);
        };
        let Some(session) = self.session.clone() else {
            return Ok(None);
        };
        Ok(Some(Stamp {
            key,
            source,
            session,
        }))
    }
    fn start_trace_recipe_preview(&mut self) -> bool {
        if self.previews.recipe_traces.tasks.is_pending()
            || self.previews.recipe_traces.pending.is_some()
            || self.previews.recipe_traces.deferred.is_some()
            || self.has_pending_operation()
            || self.previews.recipe_traces.budget_error.is_some()
            || self
                .previews.recipe_traces
                .retry_at
                .is_some_and(|at| Instant::now() < at)
        {
            return false;
        }
        let Some(asset) = self.previews.recipe_traces.wanted else {
            return false;
        };
        let stamp = match self.current_trace_stamp(asset) {
            Ok(Some(stamp)) => stamp,
            Ok(None) => {
                self.previews.recipe_traces.retry_at = None;
                self.previews.recipe_traces.awaiting_source = true;
                self.previews.recipe_traces.error = self.recipe_preview_error(asset).map(str::to_owned);
                return false;
            }
            Err(error) if error.code() == ProjectSessionErrorCode::Busy => {
                self.previews.recipe_traces.retry_at = Some(Instant::now() + Duration::from_millis(100));
                return false;
            }
            Err(error) => {
                self.previews.recipe_traces.retry_at = None;
                self.previews.recipe_traces.data = None;
                self.previews.recipe_traces.previous = None;
                self.previews.recipe_traces.previous_owned_upper = None;
                self.previews.recipe_traces.error = Some(error.to_string());
                return false;
            }
        };
        if self
            .previews.recipe_traces
            .attempted
            .as_ref()
            .is_some_and(|old| same_stamp(old, &stamp))
            && (self.previews.recipe_traces.data.is_some() || self.previews.recipe_traces.error.is_some())
        {
            self.previews.recipe_traces.retry_at = None;
            return false;
        }
        let previous = self.previews.recipe_traces.previous.clone();
        let old = self
            .previews.recipe_traces
            .previous_owned_upper
            .map(Ok)
            .unwrap_or_else(|| old_trace_upper(previous.as_deref()))
            .and_then(|n| {
                n.checked_add(self.previews.recipe_traces.external_cpu_bytes)
                    .ok_or_else(|| "Trace total caller CPU residency overflow".into())
            });
        let old = match old {
            Ok(old) => old,
            Err(error) => {
                self.previews.recipe_traces.attempted = Some(stamp);
                self.previews.recipe_traces.error = Some(error);
                self.previews.recipe_traces.data = None;
                return false;
            }
        };
        self.previews.recipe_traces.data = None;
        self.previews.recipe_traces.admission_upper = None;
        self.previews.recipe_traces.error = None;
        self.previews.recipe_traces.awaiting_source = false;
        self.previews.recipe_traces.retry_at = None;
        self.previews.recipe_traces.retries = 0;
        self.previews.recipe_traces.deferred_cancel = Default::default();
        let context = self
            .previews.recipe_traces
            .control
            .begin(cell_storage::OperationPriority::Normal);
        self.previews.recipe_traces.pending = Some(stamp.clone());
        self.previews.recipe_traces.attempted = Some(stamp.clone());
        let budget_generation = self.previews.recipe_traces.budget_generation;
        match self.previews.recipe_traces.tasks.dispatch(move || async move {
            let cancelled = || context.check(0).is_err();
            let budget = TraceRecipeBudget {
                additional_old_trace_bytes: old,
                ..Default::default()
            };
            let fast = previous.as_ref().filter(|old| {
                old.source().belongs_to_session(&stamp.session)
                    && same_phase_source(&stamp.source, old.source())
            });
            let result = (|| {
                if let Some(previous) = fast {
                    if previous.can_derive_runtime_config(&stamp.source)? {
                        return derive_trace_recipe_input(
                            stamp.source.clone(),
                            previous,
                            budget,
                            &cancelled,
                        );
                    }
                }
                build_trace_recipe_input(stamp.source.clone(), budget, &cancelled)
            })()
            .map(Arc::new)
            .and_then(|input| {
                let data = input.preview_data(stamp.key.clone())?;
                Ok((input, data))
            });
            Reply {
                stamp,
                budget_generation,
                result,
            }
        }) {
            Ok(ProjectTaskDispatch::Pending) => {
                #[cfg(test)]
                {
                    self.previews.recipe_traces.dispatch_count += 1;
                }
                true
            }
            _ => {
                self.previews.recipe_traces.pending = None;
                self.previews.recipe_traces.control.finish();
                self.previews.recipe_traces.error = Some("Trace 输入任务无法启动".into());
                false
            }
        }
    }
    /// Called even during a root write: cancel/drain then return without Session queries.
    pub(super) fn service_trace_recipe_preview(&mut self) -> Option<ProjectControllerOutcome> {
        let active = self
            .previews.recipe_traces
            .wanted
            .is_some_and(|asset| self.active_document() == Some((asset, EditorKind::RenderRecipe)));
        if self.has_pending_operation() || !active {
            self.previews.recipe_traces.clear();
        }
        if self.previews.recipe_traces.deferred.is_some()
            && self
                .previews.recipe_traces
                .retry_at
                .is_some_and(|at| Instant::now() < at)
        {
            return None;
        }
        let deferred = self.previews.recipe_traces.deferred.take();
        let was_deferred = deferred.is_some();
        if was_deferred {
            self.previews.recipe_traces.retry_at = None;
        }
        let reply = deferred.map(Ok).or_else(|| self.previews.recipe_traces.tasks.poll());
        let Some(reply) = reply else {
            self.start_trace_recipe_preview();
            return None;
        };
        let pending = self.previews.recipe_traces.pending.take();
        let cancelled = self.previews.recipe_traces.control.finish()
            || self.previews.recipe_traces.deferred_cancel.is_cancelled();
        let reply = match reply {
            Ok(reply) => reply,
            Err(error) => {
                if self.previews.recipe_traces.wanted.is_some() {
                    self.previews.recipe_traces.error = Some(error.to_string());
                }
                return Some(outcome("Trace 输入任务回执已消费"));
            }
        };
        if cancelled
            || (!was_deferred && reply.budget_generation != self.previews.recipe_traces.budget_generation)
            || self.previews.recipe_traces.wanted != Some(reply.stamp.key.version.asset)
            || pending
                .as_ref()
                .is_none_or(|old| !same_stamp(old, &reply.stamp))
            || self
                .session
                .as_ref()
                .is_none_or(|now| !same_session(now, &reply.stamp.session))
            || self.has_pending_operation()
        {
            if self.previews.recipe_traces.cancelled_for_budget
                && self.previews.recipe_traces.wanted.is_some()
                && !self.has_pending_operation()
                && self
                    .session
                    .as_ref()
                    .is_some_and(|now| same_session(now, &reply.stamp.session))
            {
                // Latest budget generation receives at most one new admission after
                // the original preparation receipt has actually been consumed.
                self.previews.recipe_traces.attempted = None;
                self.previews.recipe_traces.error = None;
                self.previews.recipe_traces.cancelled_for_budget = false;
            }
            return Some(outcome("已消费退休的 Trace 输入回执"));
        }
        if reply.result.is_ok() {
            // The completed result owns its entire new source/phase. Retire the
            // old private cache before any Busy defer/readmission strips caller O;
            // external consumers still count their own retained old DTOs separately.
            self.previews.recipe_traces.previous = None;
            self.previews.recipe_traces.previous_owned_upper = None;
            self.previews.recipe_traces.data = None;
            self.previews.recipe_traces.admission_upper = None;
        }
        let current = match self.current_trace_stamp(reply.stamp.key.version.asset) {
            Ok(Some(current)) => current,
            Err(error)
                if error.code() == ProjectSessionErrorCode::Busy
                    && self.previews.recipe_traces.retries < 8 =>
            {
                self.previews.recipe_traces.retries += 1;
                self.previews.recipe_traces.retry_at = Some(Instant::now() + Duration::from_millis(100));
                self.previews.recipe_traces.pending = Some(reply.stamp.clone());
                self.previews.recipe_traces.deferred = Some(reply);
                return Some(outcome("Trace 输入等待当前来源资格核实"));
            }
            Ok(None) => {
                self.previews.recipe_traces.data = None;
                self.previews.recipe_traces.awaiting_source = true;
                return Some(outcome("Trace 输入来源已退休"));
            }
            Err(error) => {
                self.previews.recipe_traces.data = None;
                self.previews.recipe_traces.previous = None;
                self.previews.recipe_traces.previous_owned_upper = None;
                self.previews.recipe_traces.error = Some(error.to_string());
                return Some(outcome("Trace 输入资格核实失败"));
            }
        };
        match reply.result {
            Ok((input, data)) if same_stamp(&current, &reply.stamp) => {
                // Completed deferred input may have an older historical O; only
                // current immutable ownership plus current O admits installation.
                self.previews.recipe_traces
                    .readmit(data.retained_owned_cpu_upper_bytes());
                self.previews.recipe_traces.previous_owned_upper =
                    Some(data.retained_owned_cpu_upper_bytes());
                self.previews.recipe_traces.previous = Some(input);
                self.previews.recipe_traces.data = Some(data);
                self.previews.recipe_traces.error = None;
                self.previews.recipe_traces.retry_at = None;
                self.previews.recipe_traces.retries = 0;
            }
            Ok((input, data)) if same_phase_source(&current.source, input.source()) => {
                // A late scalar view never installs under the new key. Its private
                // phase may be reused only after the fresh current source guard.
                self.previews.recipe_traces.previous = Some(input);
                self.previews.recipe_traces.previous_owned_upper =
                    Some(data.retained_owned_cpu_upper_bytes());
                self.previews.recipe_traces.attempted = None;
                self.previews.recipe_traces.data = None;
                self.previews.recipe_traces.admission_upper = None;
            }
            Ok(_) => {
                self.previews.recipe_traces.data = None;
                self.previews.recipe_traces.attempted = None;
            }
            Err(error) if same_stamp(&current, &reply.stamp) => {
                self.previews.recipe_traces.error = Some(error);
                self.previews.recipe_traces.data = None;
            }
            Err(_) => {
                self.previews.recipe_traces.attempted = None;
                self.previews.recipe_traces.data = None;
            }
        }
        Some(outcome("Trace CPU 输入回执已消费"))
    }
    pub(crate) fn trace_recipe_preview_data(
        &self,
        asset: AssetId,
    ) -> Option<Arc<TraceRecipePreviewData>> {
        if self.has_pending_operation() || self.previews.recipe_traces.wanted != Some(asset) {
            return None;
        }
        if self.previews.recipe_traces.budget_error.is_some() || self.previews.recipe_traces.admission_upper.is_none()
        {
            return None;
        }
        let data = self.previews.recipe_traces.data.as_ref()?;
        let attempted = self.previews.recipe_traces.attempted.as_ref()?;
        let current = self.current_trace_stamp(asset).ok()??;
        if data.key() != &current.key || !same_stamp(attempted, &current) {
            return None;
        }
        Some(data.clone())
    }
    pub(crate) fn trace_recipe_preview_error(&self, asset: AssetId) -> Option<&str> {
        (self.previews.recipe_traces.wanted == Some(asset)).then_some(())?;
        self.previews.recipe_traces
            .budget_error
            .as_deref()
            .or(self.previews.recipe_traces.error.as_deref())
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "trace_recipe_preview_tests.rs"]
mod tests;
