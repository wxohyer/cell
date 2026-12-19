//! Windowless read-only Recipe inspection; rendering is a later capability.
use crate::{
    render_recipe_input::{RecipeInputRequest, freeze_recipe_input_with_managed_source},
    trace_recipe_input::{TraceRecipeBudget, TraceRecipeInput, build_trace_recipe_input},
};
use cell_3d::{
    projection::ResourceVersion,
    render_recipe::{MAX_RENDER_RECIPE_BYTES, RenderRecipeAsset},
};
use cell_project::*;
use cell_storage::{CancellationToken, OperationContext};
use db::{AssetId, BlobId};
use editor_resources::managed_source_admission::{
    ManagedSourceAdmission, ManagedSourceAdmissionError, ManagedSourceReceipt,
};
use scene_editor::resource_cache::{ManagedCacheScope, ResourceCacheLimits};
use serde::{Serialize, ser::SerializeSeq};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
pub const INSPECTION_SCHEMA: &str = "cell.render_recipe_inspection";
pub const INSPECTION_VERSION: u32 = 1;
pub const MAX_REPORT_BYTES: usize = 1024 * 1024;
pub(super) const REPORT_RESERVE: u64 = 4 * 1024 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Inspect,
    Render,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OutputFormat {
    #[default]
    Png,
    Exr,
}
#[derive(Clone, Debug)]
pub struct Options {
    pub project: PathBuf,
    pub recipe_asset: AssetId,
    pub out: PathBuf,
    pub timeout: Duration,
    pub abi: render::pathtrace::TraceAbi,
    pub mode: Mode,
    /// Host output container; does not override saved sampling or denoising.
    pub format: OutputFormat,
    /// Native Host dependency selector, never a saved Recipe parameter override.
    pub oidn_library: Option<PathBuf>,
}
impl Options {
    /// Flag/value pairs, excluding argv[0]. Duplicate/unknown flags fail closed.
    pub fn parse_from(args: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let mut values = BTreeMap::new();
        let mut args = args.into_iter();
        while let Some(flag) = args.next() {
            if flag.len() > 64 {
                return Err("CLI flag exceeds 64 bytes".into());
            }
            if values.len() >= 8 {
                return Err("too many CLI options".into());
            }
            let flag = flag.into_string().map_err(|_| "CLI flag is not UTF-8")?;
            if !matches!(
                flag.as_str(),
                "--project"
                    | "--recipe-asset"
                    | "--out"
                    | "--timeout"
                    | "--abi"
                    | "--mode"
                    | "--oidn-library"
                    | "--format"
            ) {
                return Err("unknown CLI option".into());
            }
            let value = args
                .next()
                .ok_or_else(|| format!("missing value for {flag}"))?;
            if value.is_empty() || value.len() > 8192 {
                return Err("CLI value empty or exceeds 8192 bytes".into());
            }
            if values.insert(flag, value).is_some() {
                return Err("duplicate CLI option".into());
            }
        }
        let mut required = |key: &str| {
            values
                .remove(key)
                .ok_or_else(|| format!("{key} is required"))
        };
        let project = PathBuf::from(required("--project")?);
        let recipe_asset = required("--recipe-asset")?
            .into_string()
            .map_err(|_| "asset ID is not UTF-8")?
            .parse()
            .map_err(|_| "invalid Recipe asset ID")?;
        let out = PathBuf::from(required("--out")?);
        let timeout = values
            .remove("--timeout")
            .unwrap_or_else(|| "900".into())
            .into_string()
            .map_err(|_| "timeout is not UTF-8")?
            .parse::<u64>()
            .map_err(|_| "timeout requires integer seconds")?;
        if !(1..=3600).contains(&timeout) {
            return Err("timeout must be 1..3600 seconds".into());
        }
        let abi = match values
            .remove("--abi")
            .unwrap_or_else(|| "compact4".into())
            .to_str()
        {
            Some("compact4") => render::pathtrace::TraceAbi::Compact4,
            Some("extended8") => render::pathtrace::TraceAbi::Extended8,
            _ => return Err("abi must be compact4 or extended8".into()),
        };
        let mode = match values
            .remove("--mode")
            .unwrap_or_else(|| "inspect".into())
            .to_str()
        {
            Some("inspect") => Mode::Inspect,
            Some("render") => Mode::Render,
            _ => return Err("mode must be inspect or render".into()),
        };
        let oidn_library = values.remove("--oidn-library").map(PathBuf::from);
        let format = match values
            .remove("--format")
            .unwrap_or_else(|| "png".into())
            .to_str()
        {
            Some("png") => OutputFormat::Png,
            Some("exr") if mode == Mode::Render => OutputFormat::Exr,
            _ => return Err("--format must be png or exr; exr requires render mode".into()),
        };
        if let Some(path) = &oidn_library {
            if mode != Mode::Render || !path.is_absolute() {
                return Err("--oidn-library requires render mode and an absolute path".into());
            }
        }
        Ok(Self {
            project,
            recipe_asset,
            out,
            timeout: Duration::from_secs(timeout),
            abi,
            mode,
            format,
            oidn_library,
        })
    }
}
/// Numerical readonly Project port; owns no Project identity or permission.
struct ManagedProjectReadAdapter {
    scope: ManagedCacheScope,
}
impl ProjectReadAdmission for ManagedProjectReadAdapter {
    fn reserve_known_layout(
        &self,
        _phase: ProjectReadAdmissionPhase,
        known_upper_bytes: u64,
    ) -> Result<(), ProjectReadAdmissionError> {
        self.scope
            .atomic_add_known(known_upper_bytes)
            .map_err(|e| match e {
                ManagedSourceAdmissionError::Overflow => ProjectReadAdmissionError::Overflow,
                ManagedSourceAdmissionError::LimitExceeded { .. } => {
                    ProjectReadAdmissionError::BudgetExceeded
                }
                _ => ProjectReadAdmissionError::Unavailable,
            })
    }
}
fn project_read_adapter_layout_bytes() -> Result<u64, String> {
    let (layout, _) = std::alloc::Layout::new::<[std::sync::atomic::AtomicUsize; 2]>()
        .extend(std::alloc::Layout::new::<ManagedProjectReadAdapter>())
        .map_err(|_| "Project read adapter Arc layout overflow")?;
    u64::try_from(layout.pad_to_align().size())
        .map_err(|_| "Project read adapter Arc layout conversion overflow".into())
}
/// Private CLI owner, created before its first new control allocation or IO.
/// Known-only admission: Provider private/catalog/descriptor and public payload
/// escape remain incomplete. V06a2.1 adds selected raw reads, not full qualification.
pub(super) struct ManagedCliAdmission {
    // RAII admission owner kept alive while entry and cache scopes exist.
    #[allow(dead_code)]
    pub(super) domain: ManagedSourceAdmission,
    pub(super) entry: ManagedSourceReceipt,
    pub(super) cache: Arc<scene_editor::resource_cache::ResourceCache>,
    pub(super) read_admission: ProjectReadAdmissionHandle,
    // Last: all controlled cache/adapter owners above retire before this alias.
    pub(super) scope: Option<ManagedCacheScope>,
    pub(super) original_renderer_reserve: u64,
    pub(super) control_bytes: u64,
}
impl ManagedCliAdmission {
    pub(super) fn new(renderer_reserve: u64) -> Result<Self, String> {
        if renderer_reserve > 512 * 1024 * 1024 {
            return Err("renderer managed-owner reservation exceeds CPU budget".into());
        }
        let domain = ManagedSourceAdmission::new(512 * 1024 * 1024).map_err(|e| e.to_string())?;
        let control_bytes = [
            std::mem::size_of::<Self>() as u64,
            std::mem::size_of::<Inspection>() as u64,
            std::mem::size_of::<DeadlineGuard>() as u64,
            std::mem::size_of::<ProjectAuthorDocument>() as u64,
            domain
                .snapshot()
                .map_err(|e| e.to_string())?
                .control_reserve_bytes,
        ]
        .into_iter()
        .try_fold(0u64, |n, b| {
            n.checked_add(b).ok_or("CLI control layout overflow")
        })?;
        let total = renderer_reserve
            .checked_add(REPORT_RESERVE)
            .and_then(|n| n.checked_add(control_bytes))
            .and_then(|n| n.checked_add(MAX_RENDER_RECIPE_BYTES as u64))
            .ok_or("CLI initial known reserve overflow")?;
        let fixed = domain
            .snapshot()
            .map_err(|e| e.to_string())?
            .control_reserve_bytes;
        let mut entry = domain
            .reserve(
                total
                    .checked_sub(fixed)
                    .ok_or("CLI domain control mismatch")?,
            )
            .map_err(|e| e.to_string())?;
        let cache = Arc::new(
            scene_editor::resource_cache::ResourceCache::new_with_managed_admission(
                ResourceCacheLimits::default(),
                domain.clone(),
            )
            .map_err(|e| e.to_string())?,
        );
        let _early_keeper = cache
            .managed_scope()
            .ok_or("strict CLI cache missing its early keeper")?;
        // Transfer the real entry and cache owners before any provider/IO. The
        // cache already admitted its actual Arc/control layout before Arc::new.
        let entry_floor = entry.reserved_bytes();
        let scope = cache
            .cover_managed_with(&mut entry, entry_floor)
            .map_err(|e| e.to_string())?;
        scope
            .atomic_add_known(project_read_adapter_layout_bytes()?)
            .map_err(|e| e.to_string())?;
        let read_admission = ProjectReadAdmissionHandle::new(Arc::new(ManagedProjectReadAdapter {
            scope: scope.clone(),
        }));
        Ok(Self {
            domain,
            entry,
            cache,
            read_admission,
            scope: Some(scope),
            original_renderer_reserve: renderer_reserve,
            control_bytes,
        })
    }
    fn source_phase_reserved(&self) -> Result<u64, String> {
        self.original_renderer_reserve
            .checked_add(REPORT_RESERVE)
            .and_then(|n| n.checked_add(self.control_bytes))
            .and_then(|n| n.checked_add(MAX_RENDER_RECIPE_BYTES as u64))
            .ok_or_else(|| "CLI source phase reserve overflow".into())
    }
}

pub struct Inspection {
    pub(super) input: Arc<TraceRecipeInput>,
    pub(super) session: ProjectSessionHandle,
    pub(super) options: Options,
    pub(super) started: Instant,
    pub(super) deadline: Instant,
    pub(super) report_path: PathBuf,
    pub(super) warnings: Vec<String>,
    pub(super) settled_cache_upper: u64,
    // Last field: covered source/input/session owners are destroyed first.
    pub(super) managed_scope: Option<ManagedCacheScope>,
}
impl Inspection {
    pub fn input(&self) -> &Arc<TraceRecipeInput> {
        &self.input
    }
    pub fn report_path(&self) -> &Path {
        &self.report_path
    }
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }
    pub async fn report_bytes(&self, cancel: CancellationToken) -> Result<Vec<u8>, String> {
        checkpoint(&cancel, self.deadline)?;
        let _deadline = DeadlineGuard::new(
            self.deadline.saturating_duration_since(Instant::now()),
            cancel.clone(),
        )?;
        let verified = verify_current(self, &cancel).await?;
        finish_encoded_report(
            encode_report(self, MAX_REPORT_BYTES, verified),
            &cancel,
            self.deadline,
        )
    }
}
pub(super) struct DeadlineGuard {
    stop: std::sync::mpsc::Sender<()>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl DeadlineGuard {
    pub(super) fn new(timeout: Duration, cancel: CancellationToken) -> Result<Self, String> {
        let (stop, receive) = std::sync::mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("cell.recipe.inspection.deadline".into())
            .spawn(move || {
                if matches!(
                    receive.recv_timeout(timeout),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                ) {
                    cancel.cancel();
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            stop,
            worker: Some(worker),
        })
    }
}
impl Drop for DeadlineGuard {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
pub(super) fn checkpoint(cancel: &CancellationToken, deadline: Instant) -> Result<(), String> {
    if Instant::now() >= deadline {
        cancel.cancel();
        return Err("inspection timed out (cooperative deadline)".into());
    }
    if cancel.is_cancelled() {
        return Err("inspection cancelled".into());
    }
    Ok(())
}
fn finish_encoded_report(
    encoded: Result<Vec<u8>, String>,
    cancel: &CancellationToken,
    deadline: Instant,
) -> Result<Vec<u8>, String> {
    let bytes = encoded?;
    checkpoint(cancel, deadline)?;
    Ok(bytes)
}
#[cfg(test)]
fn inspection_budget(
    source: &crate::render_recipe_input::FrozenRecipeInput,
    settled_cache_upper: u64,
    overlap: u64,
    max: u64,
) -> Result<TraceRecipeBudget, String> {
    inspection_budget_with_reserve(source, settled_cache_upper, overlap, max, 0)
}
fn inspection_budget_with_reserve(
    source: &crate::render_recipe_input::FrozenRecipeInput,
    settled_cache_upper: u64,
    overlap: u64,
    max: u64,
    reserved_managed_owner_bytes: u64,
) -> Result<TraceRecipeBudget, String> {
    if max == 0 || max > 512 * 1024 * 1024 {
        return Err("inspection CPU budget profile invalid".into());
    }
    let caller = settled_cache_upper
        .checked_add(overlap)
        .ok_or("inspection cache/caller budget overflow")?;
    let minimum = source
        .statistics()
        .retained_layout_upper_bytes
        .checked_add(caller)
        .and_then(|n| n.checked_add(reserved_managed_owner_bytes))
        .ok_or("inspection source/cache budget overflow")?;
    if minimum > max {
        return Err(
            "inspection source/cache coexistence exceeds CPU budget before Trace preparation"
                .into(),
        );
    }
    Ok(TraceRecipeBudget {
        max_managed_cpu_bytes: max,
        additional_old_trace_bytes: caller,
        reserved_managed_owner_bytes,
    })
}
pub(super) fn publish_report(
    temp: &Path,
    target: &Path,
    remove: impl FnOnce(&Path) -> std::io::Result<()>,
) -> Result<Option<String>, String> {
    std::fs::hard_link(temp, target).map_err(|e| format!("inspection publication failed: {e}"))?;
    Ok(remove(temp).err().map(|error| {
        format!("inspection published; partial cleanup failed: {error}")
            .chars()
            .take(512)
            .collect()
    }))
}
fn checked_out(project: &Path, out: &Path) -> Result<PathBuf, String> {
    let name = out.file_name().ok_or("out must name a new directory")?;
    if out
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("out cannot contain parent traversal".into());
    }
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = std::fs::canonicalize(parent).map_err(|e| e.to_string())?;
    let root = std::fs::canonicalize(project).map_err(|e| e.to_string())?;
    let out = parent.join(name);
    if out.starts_with(root) {
        return Err("inspection output cannot be inside the Project".into());
    }
    match std::fs::symlink_metadata(&out) {
        Ok(_) => Err("inspection output already exists".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(out),
        Err(e) => Err(e.to_string()),
    }
}
/// Recheck normal path/alias changes near publication; not a hostile-filesystem sandbox.
pub(super) fn verify_output_location(project: &Path, out: &Path) -> Result<(), String> {
    let actual = std::fs::canonicalize(out).map_err(|e| e.to_string())?;
    let root = std::fs::canonicalize(project).map_err(|e| e.to_string())?;
    if actual != out || actual.starts_with(root) {
        return Err("inspection output location changed or aliases the Project".into());
    }
    if std::fs::symlink_metadata(out)
        .map_err(|e| e.to_string())?
        .file_type()
        .is_symlink()
    {
        return Err("inspection output directory became a symlink".into());
    }
    Ok(())
}
pub(super) fn publication_checkpoint(
    project: &Path,
    out: &Path,
    cancel: &CancellationToken,
    deadline: Instant,
) -> Result<(), String> {
    verify_output_location(project, out)?;
    #[cfg(all(test))]
    test_hooks::after_output_location();
    checkpoint(cancel, deadline)
}
/// Original read-only session throughout. Cancellation does not substitute dropping this future;
/// callers cancel the supplied token and continue awaiting retirement/error.
pub(super) async fn prepare_recipe(
    options: Options,
    cancel: CancellationToken,
) -> Result<Inspection, String> {
    prepare_recipe_with_reserve(options, cancel, 0).await
}
pub(super) async fn prepare_recipe_with_reserve(
    options: Options,
    cancel: CancellationToken,
    reserved_managed_owner_bytes: u64,
) -> Result<Inspection, String> {
    let mut managed = ManagedCliAdmission::new(reserved_managed_owner_bytes)?;
    prepare_recipe_with_admission(options, cancel, &mut managed).await
}
pub(super) async fn prepare_recipe_with_admission(
    options: Options,
    cancel: CancellationToken,
    managed: &mut ManagedCliAdmission,
) -> Result<Inspection, String> {
    let reserved_managed_owner_bytes = managed.original_renderer_reserve;
    if reserved_managed_owner_bytes > 512 * 1024 * 1024 {
        return Err("renderer managed-owner reservation exceeds CPU budget".into());
    }
    if options.mode == Mode::Inspect && options.format != OutputFormat::Png {
        return Err("EXR container requires render mode".into());
    }
    if options.mode == Mode::Inspect && options.oidn_library.is_some() {
        return Err("--oidn-library is not allowed in inspect mode".into());
    }
    let started = Instant::now();
    let deadline = started
        .checked_add(options.timeout)
        .ok_or("timeout overflow")?;
    checkpoint(&cancel, deadline)?;
    let _deadline = DeadlineGuard::new(options.timeout, cancel.clone())?;
    let out = checked_out(&options.project, &options.out)?;
    let provider =
        DesktopProjectStoreProvider::new_with_read_admission(managed.read_admission.clone())
            .map_err(|e| e.to_string())?; // Fresh original readonly registry; no cache writes.
    // Saved images must be decoded by the registered domains during open.
    provider
        .register_domain_adapters(vec![
            Arc::new(scene_editor::ThreeDResourceAdapter::new()),
            Arc::new(scene_editor::RenderRecipeProjectAdapter::new()),
        ])
        .map_err(|e| e.to_string())?;
    let session = provider
        .open_project_with_read_admission(
            ProjectLocator::DesktopPath(options.project.clone()),
            ProjectAccessMode::ReadOnly,
            Some(managed.read_admission.clone()),
        )
        .map_err(|e| e.to_string())?
        .await
        .map_err(|e| e.to_string())?;
    checkpoint(&cancel, deadline)?;
    if session.access_mode().map_err(|e| e.to_string())? != ProjectAccessMode::ReadOnly {
        return Err("inspection requires a read-only Session".into());
    }
    let project = session.manifest().project_id;
    let revision = ProjectRevision::new(
        session
            .current_explorer_snapshot()
            .map_err(|e| e.to_string())?
            .generation,
    );
    let metadata = session
        .read_asset_metadata(project, options.recipe_asset, revision)
        .await
        .map_err(|e| e.to_string())?;
    if metadata.kind != scene_editor::render_recipe_asset_kind() {
        return Err("selected asset is not a RenderRecipe".into());
    }
    let context = OperationContext {
        cancellation: cancel.clone(),
        ..Default::default()
    };
    let author = session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project,
                asset: options.recipe_asset,
                expected_project_revision: revision,
                max_bytes: MAX_RENDER_RECIPE_BYTES as u64,
            },
            context.clone().with_budget(MAX_RENDER_RECIPE_BYTES as u64),
        )
        .await
        .map_err(|e| e.to_string())?;
    if author.document.dirty || author.saved_revision.is_none() {
        return Err("inspection requires a saved Recipe, not an unsaved author document".into());
    }
    let definition = RenderRecipeAsset::decode(&author.document.bytes)
        .map_err(|e| e.to_string())?
        .definition();
    let cursor = session.author_cursor().map_err(|e| e.to_string())?;
    let cache = managed.cache.clone(); // Already admitted, same keeper, entry consumed.
    let phase_reserved = managed.source_phase_reserved()?;
    let source = Arc::new(
        freeze_recipe_input_with_managed_source(
            &session,
            RecipeInputRequest {
                project,
                asset: options.recipe_asset,
                project_revision: revision,
                author_revision: author.document.revision,
                author_cursor: cursor,
                definition,
            },
            context,
            cache.clone(),
            None,
            &mut managed.entry,
            phase_reserved,
        )
        .await
        .map_err(|e| e.to_string())?,
    );
    checkpoint(&cancel, deadline)?;
    cache.wake_cancelled_waiters();
    cache.clear_unused();
    let settled_cache_upper = cache
        .settled_residency_upper_bytes()
        .map_err(|e| format!("inspection cache is not settled: {e}"))?;
    // PreparedResources retains its accounting cache owner. Count the complete
    // settled cache again; public S cannot prove payload/metadata deduplication.
    drop(cache);
    let report_overlap = REPORT_RESERVE
        .checked_add(managed.control_bytes)
        .and_then(|n| n.checked_add(author.document.bytes.len() as u64))
        .and_then(|n| {
            n.checked_add(
                options.project.as_os_str().len() as u64
                    + options.out.as_os_str().len() as u64
                    + options
                        .oidn_library
                        .as_ref()
                        .map_or(0, |p| p.capacity() as u64),
            )
        })
        .ok_or("inspection CPU overlap overflow")?;
    let input = Arc::new(build_trace_recipe_input(
        source.clone(),
        inspection_budget_with_reserve(
            &source,
            settled_cache_upper,
            report_overlap,
            512 * 1024 * 1024,
            reserved_managed_owner_bytes,
        )?,
        &|| cancel.is_cancelled() || Instant::now() >= deadline,
    )?);
    checkpoint(&cancel, deadline)?;
    let inspection = Inspection {
        input,
        session,
        options,
        started,
        deadline,
        report_path: out.join("report.json"),
        warnings: Vec::new(),
        settled_cache_upper,
        managed_scope: managed.scope.clone(),
    };
    Ok(inspection)
}
pub async fn inspect_recipe(
    options: Options,
    cancel: CancellationToken,
) -> Result<Inspection, String> {
    if options.mode != Mode::Inspect {
        return Err("render mode is not implemented by inspection; use the render entry".into());
    }
    let mut inspection = prepare_recipe(options, cancel.clone()).await?;
    let deadline = inspection.deadline;
    let _deadline = DeadlineGuard::new(
        deadline.saturating_duration_since(Instant::now()),
        cancel.clone(),
    )?;
    let out = inspection
        .report_path
        .parent()
        .ok_or("inspection output parent missing")?
        .to_owned();
    let verified = verify_current(&inspection, &cancel).await?;
    let encoded = encode_report(&inspection, MAX_REPORT_BYTES, verified)?;
    checkpoint(&cancel, deadline)?;
    std::fs::create_dir(&out).map_err(|e| format!("cannot create new inspection output: {e}"))?;
    let temp = out.join("report.partial.json");
    let result = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|e| e.to_string())?;
        file.write_all(&encoded)
            .and_then(|_| file.flush())
            .and_then(|_| file.sync_all())
            .map_err(|e| e.to_string())?;
        checkpoint(&cancel, deadline)
    })();
    if let Err(error) = result {
        return Err(format!(
            "{error}; partial inspection retained at {}",
            out.display()
        ));
    }
    verify_current(&inspection, &cancel).await?;
    publication_checkpoint(&inspection.options.project, &out, &cancel, deadline)?;
    // A hard-link publishes this same complete file atomically with no overwrite.
    if let Some(warning) = publish_report(&temp, &inspection.report_path, |path| {
        std::fs::remove_file(path)
    })? {
        inspection.warnings.push(warning);
    }
    inspection.options.out = out;
    Ok(inspection)
}
pub(super) struct VerifiedInspection {
    pub(super) unix_ms: u64,
}
pub(super) async fn verify_current(
    inspection: &Inspection,
    cancel: &CancellationToken,
) -> Result<VerifiedInspection, String> {
    checkpoint(cancel, inspection.deadline)?;
    let key = inspection.input.source().author_key();
    if !inspection
        .input
        .source()
        .belongs_to_session(&inspection.session)
    {
        return Err("inspection input Session identity retired".into());
    }
    if inspection
        .session
        .poll_external_changes()
        .map_err(|e| e.to_string())?
        != ProjectSessionExternalState::Unchanged
    {
        return Err("Project changed externally during inspection".into());
    }
    let explorer = inspection
        .session
        .current_explorer_snapshot()
        .map_err(|e| e.to_string())?;
    if explorer.project_id != key.project
        || ProjectRevision::new(explorer.generation) != key.project_revision
        || inspection
            .session
            .author_cursor()
            .map_err(|e| e.to_string())?
            != key.author_cursor
    {
        return Err("inspection author baseline changed".into());
    }
    inspection
        .session
        .authorize_asset_views(
            key.project,
            inspection.input.source().view_asset_ids(),
            key.project_revision,
        )
        .map_err(|e| e.to_string())?;
    let author = inspection
        .session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: key.project,
                asset: key.asset,
                expected_project_revision: key.project_revision,
                max_bytes: MAX_RENDER_RECIPE_BYTES as u64,
            },
            OperationContext {
                cancellation: cancel.clone(),
                ..Default::default()
            }
            .with_budget(MAX_RENDER_RECIPE_BYTES as u64),
        )
        .await
        .map_err(|e| e.to_string())?;
    if author.document.dirty
        || author.saved_revision != key.saved_revision
        || author.document.revision != key.author_revision
        || BlobId::for_bytes(&author.document.bytes) != key.content_hash
    {
        return Err("inspection saved author identity changed".into());
    }
    checkpoint(cancel, inspection.deadline)?;
    let unix_ms = u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| "verification clock predates UNIX epoch")?
            .as_millis(),
    )
    .map_err(|_| "verification timestamp overflow")?;
    Ok(VerifiedInspection { unix_ms })
}
#[derive(Serialize)]
struct AuthorWitness {
    project: db::ProjectId,
    asset: AssetId,
    project_revision: ProjectRevision,
    author_revision: u64,
    author_cursor: Option<ProjectEditCursor>,
    saved_revision: Option<db::AssetRevisionId>,
    dirty: bool,
    content_hash: BlobId,
}
pub(super) struct Sources<'a>(pub(super) &'a BTreeMap<ResourceVersion, BlobId>);
#[derive(Serialize)]
struct VersionWitness {
    asset: AssetId,
    revision: db::AssetRevisionId,
}
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum EnvironmentWitness {
    Black,
    BuiltinNeutral,
    Texture {
        asset: AssetId,
        revision: db::AssetRevisionId,
        content_hash: BlobId,
        mip_fingerprint: BlobId,
    },
}
impl Serialize for Sources<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Item {
            asset: AssetId,
            revision: db::AssetRevisionId,
            content_hash: BlobId,
        }
        let mut seq = serializer.serialize_seq(Some(self.0.len()))?;
        for (version, hash) in self.0 {
            seq.serialize_element(&Item {
                asset: version.asset,
                revision: version.revision,
                content_hash: *hash,
            })?;
        }
        seq.end()
    }
}
#[derive(Serialize)]
pub struct InspectionReport<'a> {
    pub schema_id: String,
    pub schema_version: u32,
    mode: &'static str,
    status: &'static str,
    execution: &'static str,
    source_kind: &'static str,
    access: &'static str,
    author: AuthorWitness,
    definition: &'a cell_3d::render_recipe::AuthorRecipeDefinition,
    sources: Sources<'a>,
    model: VersionWitness,
    environment: EnvironmentWitness,
    requested_abi: &'static str,
    actual_abi: Option<&'static str>,
    source_origin: [f64; 3],
    prepared_origin: [f64; 3],
    cpu_managed_upper_bytes: u64,
    cpu_borrowed_bytes: u64,
    prepared_retained_bytes: u64,
    settled_cache_upper_bytes: u64,
    loader_peak_contract: &'static str,
    confirmed_permission: bool,
    permission_verified_at_unix_ms: u64,
    permission_is_future_token: bool,
    cooperative_timeout_seconds: u64,
    wall_seconds: f64,
}
struct BoundWriter<W> {
    inner: W,
    written: usize,
    max: usize,
}
impl<W: Write> Write for BoundWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let next = self
            .written
            .checked_add(bytes.len())
            .ok_or_else(|| std::io::Error::other("report byte counter overflow"))?;
        if next > self.max {
            return Err(std::io::Error::other(
                "inspection report exceeds bounded output",
            ));
        }
        self.inner.write_all(bytes)?;
        self.written = next;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}
fn encode_report(
    inspection: &Inspection,
    max: usize,
    verified: VerifiedInspection,
) -> Result<Vec<u8>, String> {
    if max == 0 || max > MAX_REPORT_BYTES {
        return Err("report output limit must be 1..1MiB".into());
    }
    let key = inspection.input.source().author_key();
    let stats = inspection.input.statistics();
    let managed_peak = if let Some(scope) = &inspection.managed_scope {
        stats.managed_peak_bytes.max(
            scope
                .snapshot()
                .map_err(|e| e.to_string())?
                .peak_reserved_bytes,
        )
    } else {
        stats.managed_peak_bytes
    };
    let report = InspectionReport {
        schema_id: INSPECTION_SCHEMA.into(),
        schema_version: INSPECTION_VERSION,
        mode: "inspect",
        status: "cpu_prepared",
        execution: "no_gpu_job",
        source_kind: "saved_project_recipe",
        access: "read_only",
        author: AuthorWitness {
            project: key.project,
            asset: key.asset,
            project_revision: key.project_revision,
            author_revision: key.author_revision,
            author_cursor: key.author_cursor,
            saved_revision: key.saved_revision,
            dirty: key.dirty,
            content_hash: key.content_hash,
        },
        definition: inspection.input.source().definition(),
        sources: Sources(inspection.input.source().published_sources()),
        model: VersionWitness {
            asset: inspection.input.source().model().root.asset,
            revision: inspection.input.source().model().root.revision,
        },
        environment: match inspection.input.source().environment_provenance() {
            crate::render_recipe_input::RecipeEnvironmentProvenance::Black => {
                EnvironmentWitness::Black
            }
            crate::render_recipe_input::RecipeEnvironmentProvenance::BuiltinNeutral => {
                EnvironmentWitness::BuiltinNeutral
            }
            crate::render_recipe_input::RecipeEnvironmentProvenance::Texture {
                version,
                content_hash,
                mip_fingerprint,
            } => EnvironmentWitness::Texture {
                asset: version.asset,
                revision: version.revision,
                content_hash: *content_hash,
                mip_fingerprint: *mip_fingerprint,
            },
        },
        requested_abi: match inspection.options.abi {
            render::pathtrace::TraceAbi::Compact4 => "compact4",
            render::pathtrace::TraceAbi::Extended8 => "extended8",
        },
        actual_abi: None,
        source_origin: inspection.input.source_origin(),
        prepared_origin: inspection.input.prepared_origin(),
        cpu_managed_upper_bytes: managed_peak,
        cpu_borrowed_bytes: stats.additional_old_trace_bytes,
        prepared_retained_bytes: stats.prepared_retained_bytes,
        settled_cache_upper_bytes: inspection.settled_cache_upper,
        loader_peak_contract: "same_domain_known_cache_and_typed_phase_admission; settled_cache_forecast_is_after_load; provider_catalog_descriptor_and_public_escape_bounds_incomplete",
        confirmed_permission: true,
        permission_verified_at_unix_ms: verified.unix_ms,
        permission_is_future_token: false,
        cooperative_timeout_seconds: inspection.options.timeout.as_secs(),
        wall_seconds: inspection.started.elapsed().as_secs_f64(),
    };
    let mut count = BoundWriter {
        inner: std::io::sink(),
        written: 0,
        max,
    };
    serde_json::to_writer(&mut count, &report).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(count.written)
        .map_err(|e| e.to_string())?;
    let mut writer = BoundWriter {
        inner: &mut bytes,
        written: 0,
        max,
    };
    serde_json::to_writer(&mut writer, &report).map_err(|e| e.to_string())?;
    Ok(bytes)
}

#[cfg(test)]
mod test_hooks {
    thread_local! { pub(super) static AFTER_OUTPUT_LOCATION:std::cell::RefCell<Option<Box<dyn FnOnce()>>>=std::cell::RefCell::new(None); }
    pub(super) fn after_output_location() {
        AFTER_OUTPUT_LOCATION.with(|hook| {
            let run = hook.borrow_mut().take();
            if let Some(run) = run {
                run();
            }
        });
    }
}
#[cfg(all(test, feature = "memory-authoring-test"))]
#[path = "recipe_render_cli_tests.rs"]
pub(super) mod tests;
