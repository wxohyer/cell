//! Real BrowserWebGpu async preparation and fixed-PR27 dispatch acceptance.
//! This test owns no author writer and never changes a recipe, shader or native Promise.
use crate::render_recipe_input::{RecipeInputRequest, freeze_recipe_input};
use crate::trace_recipe_input::{TraceRecipeBudget, TraceRecipeInput, build_trace_recipe_input};
use asset_preview::render_recipe_data::{
    RecipePreviewBaseline, RecipePreviewEnvironmentKey, RecipePreviewKey,
};
use asset_preview::render_recipe_inspector::{
    RecipeAuthorVersion, RecipeCandidateKind, RecipeViewLease,
};
use cell_3d::render_recipe::{MAX_RENDER_RECIPE_BYTES, RenderRecipeAsset};
use cell_id::NamespacedIdGenerator;
use cell_permission::{PrincipalContext, PrincipalId};
use cell_project::*;
use cell_storage::{MemoryStorage, OperationContext, Storage, StorageScheme, VirtualPath};
use db::{AssetId, BlobId, ProjectId, ProjectManifest, ResourceCatalog};
use render::DeviceResources;
use render::core::frame_resources::{FrameResourceBudget, FrameResourceLimits};
use render::core::resource_budget::DeviceBudgetLimits;
use render::pathtrace::{TraceAbi, TracePipelinePreparation, tracer::PathTracer};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    rc::Rc,
    sync::{Arc, Mutex},
};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);
const CPU_LIMIT: u64 = 512 * 1024 * 1024;
const MAX_EVENTS: usize = 128;
const MAX_EVENT_BYTES: usize = 4096;

#[wasm_bindgen(inline_js = r#"
let spy = null; let lastCalls=[];
export function cellPipelineFixtureUrl() { return globalThis.__cellPipelineFixtureUrl??'http://127.0.0.1:18110/fixture-manifest-01.json'; }
export async function cellPipelineFile(url,base) { const r=await fetch(new URL(url,base),{cache:'no-store'});if(!r.ok)throw new Error(`fixture file HTTP ${r.status}`);return new Uint8Array(await r.arrayBuffer()); }
export async function cellPipelineFixture(url) {
  const response = await fetch(url, {cache:'no-store'});
  if (!response.ok) throw new Error(`fixture HTTP ${response.status}`);
  return await response.text();
}
export function cellPipelineSpyInstall() {
  if (spy) throw new Error('pipeline spy already installed');
  const proto = GPUDevice.prototype;
  const original = proto.createComputePipelineAsync;
  const calls = []; let sequence=0; const devices=new WeakMap(); let nextDevice=0;
  proto.createComputePipelineAsync = function(descriptor) {
    const promise = Reflect.apply(original, this, [descriptor]);
    if (calls.length>=16) throw new Error('native pipeline event budget exceeded');
    if (!devices.has(this)) devices.set(this, ++nextDevice);
    const event={id:calls.length+1,device:devices.get(this),start:++sequence,
      label:descriptor.label??null,entry:descriptor.compute.entryPoint??null,
      constants:{...(descriptor.compute.constants??{})},settle:null,result:null,
      returnsOriginalPromise:true};
    calls.push(event);
    // Observe the original P; never return this observation's derived Promise.
    promise.then(value=>{event.settle=++sequence;event.result='Ok';},
      error=>{event.settle=++sequence;event.result='Err';event.error=String(error);});
    return promise;
  };
  spy={proto,original,calls};
}
export function cellPipelineSpySnapshot() {
  return JSON.stringify(spy?spy.calls:lastCalls);
}
export function cellPipelineSpyRestore() {
  if (spy) { lastCalls=spy.calls;spy.proto.createComputePipelineAsync=spy.original;spy=null; }
}
export function cellPipelineNextFrame() {
  return new Promise(resolve=>requestAnimationFrame(()=>resolve()));
}
export function cellPipelineReport(id, text) {
  const pre=document.createElement('pre');pre.id='cell-pipeline-report-'+id;
  pre.textContent=text;document.body.appendChild(pre);
  console.log('CELL_WEB_PIPELINE_RESULT '+text);
  const blob=new Blob([text],{type:'application/json'});
  const a=document.createElement('a');a.href=URL.createObjectURL(blob);
  a.download='cell-web-pipeline-'+id+'.json';a.textContent=a.download;
  document.body.appendChild(a);a.click();
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = cellPipelineFixtureUrl)]
    fn fixture_url() -> String;
    #[wasm_bindgen(catch, js_name = cellPipelineFile)]
    async fn fixture_file(url: &str, base: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = cellPipelineFixture)]
    async fn fixture_text(url: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = cellPipelineSpyInstall)]
    fn spy_install() -> Result<(), JsValue>;
    #[wasm_bindgen(catch, js_name = cellPipelineSpySnapshot)]
    fn spy_snapshot() -> Result<String, JsValue>;
    #[wasm_bindgen(js_name = cellPipelineSpyRestore)]
    fn spy_restore();
    #[wasm_bindgen(js_name = cellPipelineNextFrame)]
    fn next_frame() -> js_sys::Promise;
    #[wasm_bindgen(js_name = cellPipelineReport)]
    fn emit_report(id: &str, text: &str);
}
struct SpyGuard;
impl Drop for SpyGuard {
    fn drop(&mut self) {
        spy_restore();
    }
}

struct PipelineLogger;
static LOGGER: PipelineLogger = PipelineLogger;
static EVENTS: Mutex<Vec<Value>> = Mutex::new(Vec::new());
static LOG_ERROR: Mutex<Option<String>> = Mutex::new(None);
impl log::Log for PipelineLogger {
    fn enabled(&self, m: &log::Metadata<'_>) -> bool {
        m.target() == "cell_pathtrace_pipeline" && m.level() <= log::Level::Debug
    }
    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let text = record.args().to_string();
        if text.len() > MAX_EVENT_BYTES {
            *LOG_ERROR.lock().unwrap() = Some("pipeline event byte budget".into());
            return;
        }
        let Some(payload) = text.strip_prefix("CELL_PATHTRACE_PIPELINE ") else {
            return;
        };
        let mut events = EVENTS.lock().unwrap();
        if events.len() >= MAX_EVENTS {
            *LOG_ERROR.lock().unwrap() = Some("pipeline event count budget".into());
            return;
        }
        match serde_json::from_str(payload) {
            Ok(v) => events.push(v),
            Err(e) => {
                *LOG_ERROR.lock().unwrap() = Some(format!(
                    "original pipeline log parser error: {e}: {payload}"
                ))
            }
        }
    }
    fn flush(&self) {}
}
fn event_snapshot() -> Result<Vec<Value>, String> {
    if let Some(e) = LOG_ERROR.lock().unwrap().clone() {
        return Err(e);
    }
    Ok(EVENTS.lock().unwrap().clone())
}
fn native_calls() -> Result<Vec<Value>, String> {
    serde_json::from_str(&spy_snapshot().map_err(js_error)?)
        .map_err(|e| format!("original native spy parser error: {e}"))
}
fn js_error(e: JsValue) -> String {
    format!("{e:?}")
}
fn command_error(e: ProjectCommandError) -> ProjectSessionPortError {
    ProjectSessionPortError::from_command("PR27 readonly fixture", e.code, e.message)
}
fn readonly() -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        ProjectSessionErrorCode::ReadOnly,
        "PR27 readonly fixture",
        "test cannot change author data or publish",
    )
}

/// A query-only adapter over the real Project Core and real read-only Storage.
/// Every identity/permission/body/blob check runs through existing Core methods.
struct ProjectReader {
    core: ProjectResourceSession<MemoryStorage>,
    manifest: ProjectManifest,
    principal: PrincipalContext,
}
impl ProjectSessionQueryPort for ProjectReader {
    fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }
    fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        Ok(self.core.access_mode())
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        Ok(project_explorer_snapshot_from_resource_state(
            &self.manifest,
            self.core.state(),
            self.core.revision(),
            true,
        ))
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        Ok(self.core.history_state())
    }
    fn current_catalog(&self) -> Result<ResourceCatalog, ProjectSessionPortError> {
        Ok(self.core.state().catalog.clone())
    }
    fn has_unsaved_author_changes(&self) -> Result<bool, ProjectSessionPortError> {
        Ok(self.core.has_uncommitted_changes())
    }
    fn authorize_asset_views(
        &self,
        p: ProjectId,
        a: &[AssetId],
        r: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.core.authorize_asset_views(&self.principal, p, a, r)
    }
    fn read_author_document(
        &self,
        r: ProjectAuthorDocumentRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        Box::pin(async move {
            self.core
                .read_author_document(&self.principal, &r, &c)
                .await
        })
    }
    fn read_saved_author_document(
        &self,
        r: ProjectSavedAuthorDocumentRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectSavedAuthorDocument> {
        Box::pin(async move {
            self.core
                .read_saved_author_document(&self.principal, &r, &c)
                .await
        })
    }
    fn read_resource_blob(
        &self,
        r: ProjectResourceBlobRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move { self.core.read_resource_blob(&self.principal, &r, &c).await })
    }
    fn read_asset_metadata(
        &self,
        p: ProjectId,
        a: AssetId,
        r: ProjectRevision,
    ) -> ProjectSessionFuture<'_, AuthorizedAssetEntry> {
        Box::pin(async move {
            self.core
                .read_asset_metadata(&self.principal, p, a, r)
                .await
                .map_err(command_error)
        })
    }
}
impl ProjectSessionAdapterPort for ProjectReader {
    fn register_domain_adapter(
        &self,
        _: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        Err(readonly())
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        Ok(self.core.domain_adapter_count())
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        Ok(self.core.domain_adapter_names())
    }
}
impl ProjectSessionCommandPort for ProjectReader {
    fn execute_command(
        &self,
        _: ProjectCommand,
        _: String,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(async { Err(readonly()) })
    }
}
impl ProjectSessionExternalPort for ProjectReader {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async { Err(readonly()) })
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    project: String,
    files: Vec<FixtureFile>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureFile {
    path: String,
    sha256: String,
    url: String,
}
async fn load_project() -> Result<(Rc<ProjectReader>, Vec<(VirtualPath, String)>), String> {
    load_project_at(&fixture_url(), "AdvancedMaterialsEnabled.cell", 171, 27).await
}
async fn load_project_at(
    url: &str,
    name: &str,
    count: usize,
    revision: u64,
) -> Result<(Rc<ProjectReader>, Vec<(VirtualPath, String)>), String> {
    let text = fixture_text(url)
        .await
        .map_err(js_error)?
        .as_string()
        .ok_or("fixture response is not a string")?;
    if text.len() > 8 * 1024 * 1024 {
        return Err("fixture manifest exceeds 8 MiB".into());
    }
    let fixture: Fixture =
        serde_json::from_str(&text).map_err(|e| format!("original fixture parser error: {e}"))?;
    if fixture.project != name || fixture.files.len() != count {
        return Err("fixture name/count differs from original saved project".into());
    }
    let storage = MemoryStorage::default().with_read_only_scheme(StorageScheme::Project);
    let mut checks = Vec::with_capacity(count);
    let mut total = 0usize;
    let mut manifest = None;
    for f in fixture.files {
        let path = VirtualPath::new(StorageScheme::Project, &f.path).map_err(|e| e.to_string())?;
        if checks.iter().any(|(p, _)| p == &path) {
            return Err("duplicate fixture path".into());
        }
        let raw = fixture_file(&f.url, url).await.map_err(js_error)?;
        let bytes = js_sys::Uint8Array::new(&raw).to_vec();
        total = total
            .checked_add(bytes.len())
            .ok_or("fixture byte overflow")?;
        if total > 4 * 1024 * 1024 {
            return Err("enabled171 fixture exceeds fixed 4MiB test input bound".into());
        }
        if format!("{:x}", Sha256::digest(&bytes)) != f.sha256 {
            return Err(format!("fixture checksum differs: {}", f.path));
        }
        if f.path == "project.json" {
            manifest =
                Some(serde_json::from_slice::<ProjectManifest>(&bytes).map_err(|e| e.to_string())?);
        }
        checks.push((path.clone(), f.sha256));
        storage
            .insert_read_only(path, bytes)
            .map_err(|e| e.to_string())?;
    }
    let manifest = manifest.ok_or("fixture project.json missing")?;
    let principal = PrincipalContext::new(
        NamespacedIdGenerator::new(manifest.project_id.into_raw())
            .derive::<PrincipalId>("desktop-local-owner"),
    );
    let mut core =
        ProjectResourceSession::open_with_system_ids(storage, ProjectAccessMode::ReadOnly)
            .await
            .map_err(|e| format!("original Project Core open error: {e}"))?;
    if core.revision().value() != revision {
        return Err("fixture Head differs from original saved revision".into());
    }
    core.register_domain_adapter(Arc::new(scene_editor::ThreeDResourceAdapter::new()))
        .map_err(|e| e.to_string())?;
    core.register_domain_adapter(Arc::new(scene_editor::RenderRecipeProjectAdapter::new()))
        .map_err(|e| e.to_string())?;
    Ok((
        Rc::new(ProjectReader {
            core,
            manifest,
            principal,
        }),
        checks,
    ))
}
fn verify_original(
    reader: &ProjectReader,
    checks: &[(VirtualPath, String)],
    catalog: &ResourceCatalog,
    history: &ProjectHistoryState,
) -> Result<(), String> {
    verify_original_at(reader, checks, catalog, history, 27)
}
fn verify_original_at(
    reader: &ProjectReader,
    checks: &[(VirtualPath, String)],
    catalog: &ResourceCatalog,
    history: &ProjectHistoryState,
    revision: u64,
) -> Result<(), String> {
    if reader.core.revision().value() != revision
        || &reader.core.state().catalog != catalog
        || &reader.core.history_state() != history
        || reader.core.has_uncommitted_changes()
    {
        return Err("readonly Project authority changed".into());
    }
    for (path, hash) in checks {
        let bytes = reader
            .core
            .storage()
            .read(path, &OperationContext::default())
            .map_err(|e| e.to_string())?;
        if format!("{:x}", Sha256::digest(&bytes)) != *hash {
            return Err(format!("fixture bytes changed: {path}"));
        }
    }
    Ok(())
}
struct Inputs {
    name: &'static str,
    input: Arc<TraceRecipeInput>,
    dto: Arc<asset_preview::trace_recipe_data::TraceRecipePreviewData>,
}
async fn prepare_inputs(reader: &Rc<ProjectReader>) -> Result<Vec<Inputs>, String> {
    prepare_named_inputs(
        reader,
        &[
            ("AnisotropicMetal", "AnisotropicMetal"),
            ("ClothSheen", "ClothSheen"),
            ("Subsurface", "Subsurface"),
        ],
        true,
        0,
    )
    .await
}
async fn prepare_named_inputs(
    reader: &Rc<ProjectReader>,
    names: &[(&'static str, &str)],
    advanced: bool,
    additional_retained: u64,
) -> Result<Vec<Inputs>, String> {
    let port: ProjectSessionHandle = reader.clone();
    let catalog = reader.core.state().catalog.clone();
    let project = reader.manifest.project_id;
    let revision = reader.core.revision();
    let cache = Arc::new(scene_editor::resource_cache::ResourceCache::default());
    let mut all = Vec::new();
    let mut retained = additional_retained;
    for &(name, path) in names {
        let asset = catalog
            .assets
            .values()
            .find(|a| a.path.as_str() == format!("{path}.cellrenderrecipe"))
            .ok_or("recipe asset missing")?
            .id;
        let author = port
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project,
                    asset,
                    expected_project_revision: revision,
                    max_bytes: MAX_RENDER_RECIPE_BYTES as u64,
                },
                OperationContext::default(),
            )
            .await
            .map_err(|e| e.to_string())?;
        if author.document.dirty || author.saved_revision.is_none() {
            return Err("recipe must be the original saved author image".into());
        }
        let definition = RenderRecipeAsset::decode(&author.document.bytes)
            .map_err(|e| format!("original Recipe parser error: {e}"))?
            .definition();
        let p = definition.settings.parameters();
        if advanced
            && (p.output.size != [128, 128]
                || p.output.samples_per_pixel != 64
                || p.output.batch_pixels != 4096
                || p.trace.seed != 0
                || p.trace.max_bounces != 32
                || p.trace.diffuse_bounces != 32
                || p.trace.glossy_bounces != 32
                || p.trace.roulette_start != 32
                || p.trace.sampling != cell_3d::render_recipe::RecipeSampling::Sobol4
                || p.output.denoise != cell_3d::render_recipe::RecipeDenoise::Off)
        {
            return Err(format!("original recipe settings differ: {name}"));
        }
        let frozen = Arc::new(
            freeze_recipe_input(
                &port,
                RecipeInputRequest {
                    project,
                    asset,
                    project_revision: revision,
                    author_revision: author.document.revision,
                    author_cursor: None,
                    definition,
                },
                OperationContext::default(),
                cache.clone(),
                None,
            )
            .await
            .map_err(|e| format!("original frozen input error: {e}"))?,
        );
        let input = Arc::new(
            build_trace_recipe_input(
                frozen.clone(),
                TraceRecipeBudget {
                    additional_old_trace_bytes: retained,
                    ..Default::default()
                },
                &|| false,
            )
            .map_err(|e| format!("original model bridge/prepare error: {e}"))?,
        );
        let key = RecipePreviewKey {
            baseline: RecipePreviewBaseline {
                author_cursor: None,
                saved_revision: author.saved_revision,
                dirty: false,
                content_hash: BlobId::for_bytes(&author.document.bytes),
            },
            version: RecipeAuthorVersion {
                project,
                asset,
                project_revision: revision,
                author_revision: author.document.revision,
            },
            lease: RecipeViewLease {
                session_generation: 1,
                view_generation: all.len() as u64 + 1,
            },
            options_generation: 1,
            candidate_generation: 1,
            kind: RecipeCandidateKind::Author,
            model: frozen.model().root,
            environment: match frozen.environment_provenance() {
                crate::render_recipe_input::RecipeEnvironmentProvenance::Black => {
                    RecipePreviewEnvironmentKey::Black
                }
                crate::render_recipe_input::RecipeEnvironmentProvenance::BuiltinNeutral => {
                    RecipePreviewEnvironmentKey::BuiltinNeutral
                }
                crate::render_recipe_input::RecipeEnvironmentProvenance::Texture {
                    version,
                    content_hash,
                    mip_fingerprint,
                } => RecipePreviewEnvironmentKey::Texture {
                    version: *version,
                    content_hash: *content_hash,
                    mip_fingerprint: *mip_fingerprint,
                },
            },
        };
        let dto = input.preview_data(key).map_err(|e| e.to_string())?;
        retained = retained
            .checked_add(input.statistics().managed_peak_bytes)
            .ok_or("CPU retention sum overflow")?;
        if retained > CPU_LIMIT {
            return Err("original input owners exceed 512MiB bound".into());
        }
        all.push(Inputs { name, input, dto });
    }
    Ok(all)
}

async fn device_domain() -> Result<Arc<DeviceResources>, String> {
    let instance = Arc::new(wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::BROWSER_WEBGPU,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    }));
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions::default())
        .await
        .map_err(|e| format!("original adapter error: {e}"))?;
    if adapter.get_info().backend != wgpu::Backend::BrowserWebGpu {
        return Err("test requires the real BrowserWebGpu backend".into());
    }
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .map_err(|e| format!("original device error: {e}"))?;
    Ok(DeviceResources::new(
        instance,
        device,
        queue,
        DeviceBudgetLimits::default(),
    ))
}
async fn frame() -> Result<(), String> {
    JsFuture::from(next_frame()).await.map_err(js_error)?;
    Ok(())
}
fn stage(events: &[Value], kind: &str) -> Result<Value, String> {
    events
        .iter()
        .find(|e| e["event"] == "Stage" && e["stage"] == kind)
        .cloned()
        .ok_or_else(|| format!("actual Render Stage/{kind} event missing: {events:?}"))
}
fn verify_request_protocol(events: &[Value], queued: bool) -> Result<(), String> {
    let creation = stage(events, "Creation")?;
    let join = stage(events, "WaitingJoin")?;
    if creation["index"] != 10 {
        return Err("original advanced opaque fixture must use actual key index10".into());
    }
    for field in ["index", "cache", "state", "domain"] {
        if creation[field] != join[field] {
            return Err(format!("actual same-key join differs at {field}"));
        }
    }
    if creation["interest"] == join["interest"] {
        return Err("two owner interests incorrectly alias".into());
    }
    if queued {
        let c = events
            .iter()
            .find(|e| {
                e["event"] == "Stage" && e["stage"] == "Creation" && e["state"] != creation["state"]
            })
            .ok_or("actual distinct creation ticket missing")?;
        if c["index"] != 8
            || c["index"] == creation["index"]
            || c["cache"] != creation["cache"]
            || c["domain"] != creation["domain"]
        {
            return Err("distinct source key/domain is not the original shared cache".into());
        }
        let push = events
            .iter()
            .find(|e| {
                e["event"] == "QueuePush" && e["result"] == "Queued" && e["state"] == c["state"]
            })
            .ok_or("actual distinct QueuePush/Queued event missing")?;
        if push["len_after"] != 1 || push["active_before"] != 1 {
            return Err(format!(
                "actual one-active/one-queued admission differs: {push}"
            ));
        }
    }
    Ok(())
}
fn verify_ready_protocol(events: &[Value], queued: bool) -> Result<(), String> {
    let a = stage(events, "Creation")?;
    let b = stage(events, "WaitingJoin")?;
    let ready = |interest: &Value| {
        events
            .iter()
            .find(|e| e["event"] == "ReadyLease" && &e["interest"] == interest)
            .ok_or("actual ReadyLease event missing")
    };
    let ra = ready(&a["interest"])?;
    let rb = ready(&b["interest"])?;
    if ra["resource"] != rb["resource"] || ra["state"] != rb["state"] {
        return Err("two true Ready owners did not retain the same actual GPU resource".into());
    }
    if queued {
        let c = events
            .iter()
            .find(|e| e["event"] == "Stage" && e["stage"] == "Creation" && e["state"] != a["state"])
            .ok_or("actual C creation missing")?;
        if !events.iter().any(|e| {
            e["event"] == "QueueFinish"
                && e["result"] == "Take"
                && e["previous_state"] == a["state"]
                && e["previous_index"] == a["index"]
                && e["next_state"] == c["state"]
                && e["next_index"] == c["index"]
                && e["len_before"] == 1
                && e["len_after"] == 0
        }) {
            return Err("actual queue Take did not consume the exact C ticket from depth1".into());
        }
        let rc = ready(&c["interest"])?;
        if rc["state"] != c["state"]
            || rc["index"] != c["index"]
            || rc["resource"] == ra["resource"]
        {
            return Err(
                "actual C ReadyLease differs from its ticket or aliases the A resource".into(),
            );
        }
    }
    Ok(())
}
fn verify_native_constants(calls: &[Value], queued: bool) -> Result<(), String> {
    let is = |value: Option<&Value>, expected: f64| {
        value.is_some_and(|v| v.as_f64() == Some(expected) || v.as_bool() == Some(expected == 1.))
    };
    let first = calls.first().ok_or("actual original native call missing")?;
    let a = first["constants"]
        .as_object()
        .ok_or("actual A constants object missing")?;
    if !is(a.get("CELL_ADVANCED_SURFACE"), 1.)
        || a.get("CELL_SOLID_TRANSPORT")
            .is_some_and(|v| !is(Some(v), 0.))
    {
        return Err(format!(
            "actual A native constants differ from original Adv1/Soliddefaultfalse: {a:?}"
        ));
    }
    if queued {
        let c = calls.get(1).ok_or("actual C native call missing")?["constants"]
            .as_object()
            .ok_or("actual C constants object missing")?;
        if !is(c.get("CELL_SOLID_TRANSPORT"), 1.) || !is(c.get("CELL_ADVANCED_SURFACE"), 0.) {
            return Err(format!(
                "actual C native constants differ from original Solid1/Adv0: {c:?}"
            ));
        }
    }
    Ok(())
}
async fn wait_ready(owners: &mut [TracePipelinePreparation]) -> Result<(), String> {
    let begin = js_sys::Date::now();
    loop {
        let mut ready = true;
        for owner in owners.iter_mut() {
            ready &= owner
                .poll()
                .map_err(|e| format!("original renderer preparation error: {e}"))?;
        }
        if ready {
            return Ok(());
        }
        if js_sys::Date::now() - begin > 240000. {
            return Err("real pipeline preparation did not settle within 240s; no Promise delay was inserted".into());
        }
        // Ordinary browser frames service real completion; this does not gate,
        // alter or delay the original native compilation Promise.
        frame().await?;
    }
}
fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(DIGITS[((n >> 18) & 63) as usize] as char);
        out.push(DIGITS[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            DIGITS[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            DIGITS[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}
async fn dispatch_original(
    domain: Arc<DeviceResources>,
    source: &Inputs,
    held_inputs: u64,
) -> Result<Value, String> {
    let mut job = source
        .input
        .render_plan()
        .create_job(domain.clone(), TraceAbi::Compact4, None)
        .map_err(|e| format!("original RenderJob create error: {e}"))?;
    let expected_size = source.input.output().size;
    let expected_spp = source.input.output().samples_per_pixel;
    if [job.width, job.height] != expected_size || job.target_spp != expected_spp {
        return Err("original RenderJob size/SPP changed".into());
    }
    job.tile_pixels = source.input.output().batch_pixels;
    let start = js_sys::Date::now();
    let mut readback_peak = 0u64;
    while !job.is_complete() {
        let old = job
            .image
            .as_ref()
            .map(|i| i.retained_layout_bytes())
            .transpose()
            .map_err(|e| e.to_string())?
            .unwrap_or(0) as u64;
        let admission = |bytes: usize| -> Result<(), String> {
            if held_inputs
                .checked_add(old)
                .and_then(|n| n.checked_add(bytes as u64))
                .is_none_or(|n| n > CPU_LIMIT)
            {
                Err("original 512MiB CPU/readback admission exceeded".into())
            } else {
                Ok(())
            }
        };
        job.retire_completed_with_image_admission(&admission, |image, ()| {
            admission(image.retained_layout_bytes()?)?;
            Ok(Arc::new(image))
        })
        .map_err(|e| format!("original RenderJob retirement error: {e}"))?;
        if job.is_complete() {
            break;
        }
        if job.needs_encode() && domain.has_submission_capacity() {
            let mut encoder =
                domain
                    .device()
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("Cell exact PR27 browser pipeline acceptance"),
                    });
            let mut pins = domain.new_frame().map_err(|e| e.to_string())?;
            let mut resources = FrameResourceBudget::new(FrameResourceLimits::default());
            if let Some(batch) = job
                .encode_next_with_image_admission(
                    &mut encoder,
                    &mut pins,
                    &mut resources,
                    &admission,
                )
                .map_err(|e| format!("original RenderJob encode error: {e}"))?
            {
                domain
                    .submit_tracked(encoder.finish(), pins)
                    .map_err(|e| format!("original tracked submission error: {e}"))?;
                domain
                    .queue()
                    .on_submitted_work_done(batch.into_completion());
            }
        }
        readback_peak = readback_peak.max(old);
        if js_sys::Date::now() - start > 240000. {
            return Err("original 128x128 64SPP job did not complete within 240s".into());
        }
        frame().await?;
    }
    let image = job.image.as_ref().ok_or("actual raw readback missing")?;
    image
        .validate_diagnostics()
        .map_err(|e| format!("original diagnostic validation error: {e}"))?;
    if [image.width, image.height] != expected_size
        || image.samples.iter().any(|n| *n != expected_spp)
    {
        return Err("actual raw readback does not contain original samples per pixel".into());
    }
    let raw: Vec<u8> = image
        .pixels
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    Ok(
        json!({"recipe":source.name,"width":image.width,"height":image.height,"spp":expected_spp,"seed":source.input.settings().seed,
        "recipe_asset":source.dto.key().version.asset.to_string(),"recipe_pr":source.dto.key().version.project_revision.value(),
        "model":format!("{:?}",source.input.configured().model()),"material_sources":format!("{:?}",source.input.configured().material_sources()),
        "checked_references":format!("{:?}",source.input.configured().checked_references()),
        "raw_encoding":"rgba32f-little-endian","raw_sha256":format!("{:x}",Sha256::digest(&raw)),"raw_base64":base64(&raw),
        "quality":{"formal_diagnostics_valid":true,"invalid_samples":image.invalid_samples,"all_components_finite":image.pixels.iter().flatten().all(|v|v.is_finite()),"original_sealed_quality_checker":"Root runs unchanged checker/byte comparison on this original raw readback; no new numeric acceptance threshold added"},
        "readback_peak_bytes":readback_peak,"cpu_input_bound":held_inputs}),
    )
}

async fn case_body(queued: bool) -> Result<Value, String> {
    let (reader, checks) = load_project().await?;
    let catalog = reader.core.state().catalog.clone();
    let history = reader.core.history_state();
    let inputs = prepare_inputs(&reader).await?;
    let held_inputs = inputs.iter().try_fold(0u64, |n, s| {
        n.checked_add(s.input.statistics().managed_peak_bytes)
            .ok_or("CPU input bound overflow")
    })?;
    if held_inputs > CPU_LIMIT {
        return Err("all original CPU input owners exceed 512MiB".into());
    }
    let domain = device_domain().await?;
    spy_install().map_err(js_error)?;
    let _spy = SpyGuard;
    EVENTS.lock().unwrap().clear();
    *LOG_ERROR.lock().unwrap() = None;
    let mut owners = vec![PathTracer::prepare_pipeline(
        domain.clone(),
        inputs[0].input.prepared(),
        TraceAbi::Compact4,
    )?];
    // SpawnLocal promises start naturally on the next microtask. There is no
    // timer, artificial compiler delay, Promise substitution or callback request.
    JsFuture::from(js_sys::Promise::resolve(&JsValue::UNDEFINED))
        .await
        .map_err(js_error)?;
    let first = native_calls()?;
    verify_native_constants(&first, false)?;
    if first.len() != 1 || !first[0]["settle"].is_null() {
        return Err(format!(
            "real native pending window was not hit; original Promise was not lengthened: {first:?}"
        ));
    }
    // Both requests are synchronous within this exact continuation batch.
    owners.push(PathTracer::prepare_pipeline(
        domain.clone(),
        inputs[1].input.prepared(),
        TraceAbi::Compact4,
    )?);
    if queued {
        owners.push(PathTracer::prepare_pipeline(
            domain.clone(),
            inputs[2].input.prepared(),
            TraceAbi::Compact4,
        )?);
    }
    let requested = event_snapshot()?;
    verify_request_protocol(&requested, queued)?;
    let immediate = native_calls()?;
    if immediate.len() != 1 || !immediate[0]["settle"].is_null() {
        return Err("original native Promise settled during the synchronous B/C requests".into());
    }
    wait_ready(&mut owners).await?;
    let events = event_snapshot()?;
    verify_ready_protocol(&events, queued)?;
    let settled = native_calls()?;
    if settled.len() != if queued { 2 } else { 1 }
        || settled
            .iter()
            .any(|c| c["result"] != "Ok" || c["returnsOriginalPromise"] != true)
    {
        return Err(format!(
            "actual native calls/settlement differ: {settled:?}"
        ));
    }
    verify_native_constants(&settled, queued)?;
    if settled.iter().any(|c| c["device"] != settled[0]["device"]) {
        return Err("requests did not use one actual native device".into());
    }
    if queued
        && settled[1]["start"].as_u64().ok_or("start marker missing")?
            <= settled[0]["settle"]
                .as_u64()
                .ok_or("settle marker missing")?
    {
        return Err("distinct native call began before original Promise settlement".into());
    }
    let validation = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let oom = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let internal = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Internal);
    let mut raw = Vec::new();
    for source in inputs.iter().take(if queued { 3 } else { 2 }) {
        raw.push(dispatch_original(domain.clone(), source, held_inputs).await?);
    }
    let internal = internal.pop().await;
    let oom = oom.pop().await;
    let validation = validation.pop().await;
    if internal.is_some() || oom.is_some() || validation.is_some() {
        return Err(format!(
            "actual GPU scopes validation={validation:?} oom={oom:?} internal={internal:?}"
        ));
    }
    verify_original(&reader, &checks, &catalog, &history)?;
    Ok(
        json!({"passed":true,"case":if queued{"one-active-one-queued"}else{"same-key-two-real-owners"},"project":reader.manifest.project_id.to_string(),"pr":27,"fixture_files":171,
        "source_unchanged":true,"full_recipe_unchanged":true,"microtask":"one resolved Promise; no timer/native Promise delay", "actual_app_features":["pathtrace"],"scene_demo_feature_enabled":cfg!(feature="scene-demo"),
        "requests":requested,"render_events":events,"native_promise_events":settled,"active_max":1,"queue_depth":if queued{1}else{0},
        "gpu_scopes":{"validation":null,"oom":null,"internal":null},"raw":raw}),
    )
}
fn initialize_logger() {
    static INITIALIZED: std::sync::Once = std::sync::Once::new();
    INITIALIZED.call_once(|| {
        log::set_logger(&LOGGER).expect("exclusive acceptance test logger");
        log::set_max_level(log::LevelFilter::Debug);
    });
}
async fn run_case(queued: bool) {
    initialize_logger();
    let id = if queued { "queued" } else { "shared" };
    match case_body(queued).await {
        Ok(report) => emit_report(id, &serde_json::to_string(&report).unwrap()),
        Err(error) => {
            let report = json!({"case":id,"passed":false,"original_error":error,"render_events":event_snapshot().unwrap_or_default(),"native_promise_events":native_calls().unwrap_or_default()});
            emit_report(id, &serde_json::to_string(&report).unwrap());
            panic!("original browser integration failure: {error}");
        }
    }
}
#[wasm_bindgen_test(async)]
async fn original_pr27_two_sources_share_the_same_actual_native_promise() {
    run_case(false).await;
}
#[wasm_bindgen_test(async)]
async fn original_pr27_distinct_sss_ticket_waits_for_original_native_promise() {
    run_case(true).await;
}

/// All contenders come from existing saved projects. This adds neither author
/// parameters nor ABI variants to obtain extra queue identities.
struct FifoFixture {
    readers: [Rc<ProjectReader>; 3],
    checks: [Vec<(VirtualPath, String)>; 3],
    before: Vec<(ResourceCatalog, ProjectHistoryState)>,
    inputs: Vec<Inputs>,
    held: u64,
}
impl FifoFixture {
    fn verify_originals(&self) -> Result<(), String> {
        for (((reader, checks), snapshot), revision) in self
            .readers
            .iter()
            .zip(&self.checks)
            .zip(&self.before)
            .zip([27, 19, 7])
        {
            verify_original_at(reader, checks, &snapshot.0, &snapshot.1, revision)?;
        }
        Ok(())
    }
}
async fn load_fifo_fixture() -> Result<FifoFixture, String> {
    let (advanced, advanced_checks) = load_project().await?;
    let base = fixture_url();
    let sibling = |name: &str| {
        base.rsplit_once('/')
            .map(|(prefix, _)| format!("{prefix}/{name}"))
            .ok_or("fixture URL has no parent")
    };
    let (thin, thin_checks) = load_project_at(
        &sibling("thin-manifest-01.json")?,
        "ThinNativeQA.cell",
        110,
        19,
    )
    .await?;
    let (coat, coat_checks) =
        load_project_at(&sibling("coat-manifest-01.json")?, "PbrCoat.cell", 53, 7).await?;
    let readers = [&advanced, &thin, &coat];
    let before: Vec<_> = readers
        .iter()
        .map(|r| (r.core.state().catalog.clone(), r.core.history_state()))
        .collect();
    let mut inputs = prepare_inputs(&advanced).await?;
    let retained_bytes = |inputs: &[Inputs]| {
        inputs.iter().try_fold(0u64, |n, s| {
            n.checked_add(s.input.statistics().managed_peak_bytes)
                .ok_or("cross-project retained input overflow")
        })
    };
    let prior = retained_bytes(&inputs)?;
    inputs
        .extend(prepare_named_inputs(&thin, &[("ThinTransmission", "View")], false, prior).await?);
    let prior = retained_bytes(&inputs)?;
    inputs.extend(
        prepare_named_inputs(&coat, &[("Clearcoat", "ControlledRaw")], false, prior).await?,
    );
    let indices = [10u64, 10, 8, 1, 2];
    for (source, expected) in inputs.iter().zip(indices) {
        let specialization = render::pathtrace::tracer::TraceTransportSpecialization::for_prepared(
            source.input.prepared(),
        );
        let actual = if specialization.is_solid() {
            8
        } else if specialization.is_coated() {
            2
        } else if specialization.is_thin() {
            1
        } else {
            0
        } + if specialization.has_advanced_surface() {
            10
        } else {
            0
        };
        if actual != expected {
            return Err(format!(
                "original source key mismatch {}: {specialization:?}",
                source.name
            ));
        }
        let p = source.input.output();
        let settings = source.input.settings();
        if source.name == "ThinTransmission"
            && (p.size != [256, 256]
                || p.samples_per_pixel != 16
                || p.batch_pixels != 2048
                || settings.max_bounces != 2
                || settings.seed != 0)
        {
            return Err("original Thin recipe settings changed".into());
        }
        if source.name == "Clearcoat"
            && (p.size != [256, 256]
                || p.samples_per_pixel != 64
                || p.batch_pixels != 4096
                || settings.max_bounces != 4
                || settings.seed != 0)
        {
            return Err("original Coat recipe settings changed".into());
        }
    }
    let held = inputs.iter().try_fold(0u64, |n, s| {
        n.checked_add(s.input.statistics().managed_peak_bytes)
            .ok_or("held input overflow")
    })?;
    if held > CPU_LIMIT {
        return Err("five original CPU inputs exceed 512MiB".into());
    }
    Ok(FifoFixture {
        readers: [advanced, thin, coat],
        checks: [advanced_checks, thin_checks, coat_checks],
        before,
        inputs,
        held,
    })
}
async fn multi_fifo_body(mode: u8) -> Result<Value, String> {
    let fixture = load_fifo_fixture().await?;
    let inputs = &fixture.inputs;
    let held = fixture.held;
    let indices = [10u64, 10, 8, 1, 2];
    let domain = device_domain().await?;
    spy_install().map_err(js_error)?;
    let _spy = SpyGuard;
    EVENTS.lock().unwrap().clear();
    *LOG_ERROR.lock().unwrap() = None;
    let order: [usize; 4] = if mode == 1 {
        [0, 3, 4, 2]
    } else {
        [0, 2, 4, 3]
    };
    let mut owners = Vec::new();
    for (position, &source) in order.iter().enumerate() {
        owners.push(PathTracer::prepare_pipeline(
            domain.clone(),
            inputs[source].input.prepared(),
            TraceAbi::Compact4,
        )?);
        if mode == 0 {
            wait_ready(&mut owners).await?;
        } else if position == 0 {
            // One ordinary microtask starts the worker. The original native
            // Promise must still be pending; there is no delay or retry fallback.
            JsFuture::from(js_sys::Promise::resolve(&JsValue::UNDEFINED))
                .await
                .map_err(js_error)?;
            let calls = native_calls()?;
            if calls.len() != 1 || !calls[0]["settle"].is_null() {
                return Err("natural original pending window not hit".into());
            }
        }
    }
    if mode != 0 {
        let calls = native_calls()?;
        if calls.len() != 1 || !calls[0]["settle"].is_null() {
            return Err("native Promise settled during synchronous three-ticket admission".into());
        }
        // Real same-key interests must not become extra FIFO producer entries.
        owners.push(PathTracer::prepare_pipeline(
            domain.clone(),
            inputs[1].input.prepared(),
            TraceAbi::Compact4,
        )?);
        owners.push(PathTracer::prepare_pipeline(
            domain.clone(),
            inputs[2].input.prepared(),
            TraceAbi::Compact4,
        )?);
    }
    let requested = event_snapshot()?;
    let creation: Vec<_> = requested
        .iter()
        .filter(|e| e["event"] == "Stage" && e["stage"] == "Creation")
        .collect();
    if creation.len() != 4 {
        return Err("must create exactly four original distinct pipeline tickets".into());
    }
    for (position, (ticket, source)) in creation.iter().zip(order).enumerate() {
        if ticket["index"] != indices[source]
            || ticket["cache"] != creation[0]["cache"]
            || ticket["domain"] != creation[0]["domain"]
            || creation[..position]
                .iter()
                .any(|old| old["state"] == ticket["state"])
        {
            return Err("actual distinct ticket/key/domain identity changed".into());
        }
    }
    if mode != 0 {
        let pushes: Vec<_> = requested
            .iter()
            .filter(|e| e["event"] == "QueuePush")
            .collect();
        if pushes.len() != 4 {
            return Err("same-key interests inserted extra queue producers".into());
        }
        if pushes[0]["state"] != creation[0]["state"]
            || pushes[0]["index"] != creation[0]["index"]
            || pushes[0]["cache"] != creation[0]["cache"]
            || pushes[0]["domain"] != creation[0]["domain"]
            || pushes[0]["head_before"] != 0
            || pushes[0]["head_after"] != 0
            || pushes[0]["result"] != "Start"
            || pushes[0]["active_before"] != 0
            || pushes[0]["len_before"] != 0
            || pushes[0]["len_after"] != 0
        {
            return Err("first actual producer did not start from idle".into());
        }
        for position in 1..4 {
            let push = pushes[position];
            if push["result"] != "Queued"
                || push["state"] != creation[position]["state"]
                || push["index"] != creation[position]["index"]
                || push["active_before"] != 1
                || push["head_before"] != 0
                || push["head_after"] != 0
                || push["len_before"] != position - 1
                || push["len_after"] != position
            {
                return Err(format!("actual depth3 FIFO admission mismatch: {push}"));
            }
        }
        let joins: Vec<_> = requested
            .iter()
            .filter(|e| e["event"] == "Stage" && e["stage"] == "WaitingJoin")
            .collect();
        if joins.len() != 2 {
            return Err("expected real active and queued same-key joins".into());
        }
        for (join, index) in joins.iter().zip([10u64, 8]) {
            let ticket = creation
                .iter()
                .find(|e| e["index"] == index)
                .ok_or("join producer missing")?;
            for field in ["cache", "domain", "state", "index"] {
                if join[field] != ticket[field] {
                    return Err("join lost original producer identity".into());
                }
            }
            if join["interest"] == ticket["interest"] {
                return Err("join interest aliases creator".into());
            }
        }
    }
    wait_ready(&mut owners).await?;
    let events = event_snapshot()?;
    let begin: Vec<_> = events
        .iter()
        .filter(|e| e["event"] == "NativeCallBegin")
        .collect();
    let returns: Vec<_> = events
        .iter()
        .filter(|e| e["event"] == "NativeCallReturn")
        .collect();
    let finish: Vec<_> = events
        .iter()
        .filter(|e| e["event"] == "QueueFinish")
        .collect();
    let native = native_calls()?;
    if begin.len() != 4 || returns.len() != 4 || finish.len() != 4 || native.len() != 4 {
        return Err("actual native/finish counts must each be four".into());
    }
    for position in 0..4 {
        let ticket = creation[position];
        for e in [begin[position], returns[position]] {
            for field in ["cache", "domain", "state", "index"] {
                if e[field] != ticket[field] {
                    return Err(
                        "native execution order differs from original insertion order".into(),
                    );
                }
            }
        }
        if returns[position]["result"] != "Ok"
            || native[position]["result"] != "Ok"
            || native[position]["entry"] != "trace_main"
            || native[position]["returnsOriginalPromise"] != true
            || native[position]["device"] != native[0]["device"]
        {
            return Err("actual native Promise/device failure".into());
        }
        let constants = &native[position]["constants"];
        for (key, expected) in [
            ("CELL_ADVANCED_SURFACE", ticket["index"] == 10),
            ("CELL_SOLID_TRANSPORT", ticket["index"] == 8),
            ("CELL_THIN_TRANSPORT", ticket["index"] == 1),
            ("CELL_COAT_TRANSPORT", ticket["index"] == 2),
        ] {
            let value = constants.get(key).and_then(Value::as_f64).unwrap_or(0.);
            if value != if expected { 1. } else { 0. } {
                return Err(format!(
                    "actual native descriptor order mismatch {key}: {constants}"
                ));
            }
        }
        if position > 0
            && native[position]["start"]
                .as_u64()
                .ok_or("native start missing")?
                <= native[position - 1]["settle"]
                    .as_u64()
                    .ok_or("native settle missing")?
        {
            return Err("actual native calls overlapped or overtook".into());
        }
        let end = finish[position];
        let event_position = |event: &Value| {
            events
                .iter()
                .position(|value| value == event)
                .ok_or("event not retained")
        };
        if event_position(begin[position])? >= event_position(returns[position])?
            || event_position(returns[position])? >= event_position(end)?
            || (position < 3 && event_position(end)? >= event_position(begin[position + 1])?)
        {
            return Err("actual begin/return/Take timeline order differs".into());
        }
        if end["previous_state"] != ticket["state"] || end["previous_index"] != ticket["index"] {
            return Err("finish previous ticket differs".into());
        }
        if mode != 0 && position < 3 {
            if end["result"] != "Take"
                || end["next_state"] != creation[position + 1]["state"]
                || end["next_index"] != creation[position + 1]["index"]
                || end["head_before"] != position
                || end["head_after"] != position + 1
                || end["len_before"] != 3 - position
                || end["len_after"] != 2 - position
                || end["active_after"] != 1
            {
                return Err(format!("actual FIFO Take mismatch: {end}"));
            }
        } else if end["result"] != "Idle"
            || end["len_before"] != 0
            || end["len_after"] != 0
            || end["active_after"] != 0
        {
            return Err("queue did not drain to actual Idle".into());
        }
        // ReadyLease is correlated to each ticket, not used as execution timing.
        let ready = events
            .iter()
            .find(|e| e["event"] == "ReadyLease" && e["interest"] == ticket["interest"])
            .ok_or("ticket ReadyLease missing")?;
        if ready["cache"] != ticket["cache"]
            || ready["domain"] != ticket["domain"]
            || event_position(returns[position])? >= event_position(ready)?
            || ready["state"] != ticket["state"]
            || ready["index"] != ticket["index"]
        {
            return Err("ReadyLease differs from original ticket".into());
        }
        for older in creation.iter().take(position) {
            let old = events
                .iter()
                .find(|e| e["event"] == "ReadyLease" && e["interest"] == older["interest"])
                .ok_or("older ReadyLease missing")?;
            if ready["resource"] == old["resource"] {
                return Err("distinct keys alias same Ready resource".into());
            }
        }
    }
    if mode != 0 {
        for join in requested
            .iter()
            .filter(|e| e["event"] == "Stage" && e["stage"] == "WaitingJoin")
        {
            let original = creation
                .iter()
                .find(|e| e["state"] == join["state"])
                .ok_or("join creator missing")?;
            let resource = |interest: &Value| {
                events
                    .iter()
                    .find(|e| e["event"] == "ReadyLease" && &e["interest"] == interest)
                    .map(|e| &e["resource"])
            };
            if resource(&join["interest"]).is_none()
                || resource(&join["interest"]) != resource(&original["interest"])
            {
                return Err("active/queued join did not share actual Ready resource".into());
            }
        }
    }
    let validation = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let oom = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let internal = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Internal);
    let mut raw = Vec::new();
    for source in inputs {
        raw.push(dispatch_original(domain.clone(), source, held).await?);
    }
    let errors = [
        internal.pop().await,
        oom.pop().await,
        validation.pop().await,
    ];
    if errors.iter().any(Option::is_some) {
        return Err(format!("actual GPU scopes: {errors:?}"));
    }
    if native_calls()?.len() != 4 {
        return Err("Jobs compiled an additional pipeline instead of acquiring Ready".into());
    }
    fixture.verify_originals()?;
    Ok(
        json!({"passed":true,"case":if mode==0{"serial-original-control"}else if mode==1{"three-queued-ascending"}else{"three-queued-descending"},"fixture_files":[171,110,53],"project_revisions":[27,19,7],"source_unchanged":true,"full_recipe_unchanged":true,"abi":"Compact4","queue_depth":if mode==0{0}else{3},"active_max":1,"requested_indices":order.map(|i|indices[i]),"requests":requested,"render_events":events,"native_promise_events":native,"gpu_scopes":{"validation":null,"oom":null,"internal":null},"raw":raw}),
    )
}
async fn run_multi_fifo(mode: u8) {
    initialize_logger();
    let id = if mode == 0 {
        "fifo-serial"
    } else if mode == 1 {
        "fifo-ascending"
    } else {
        "fifo-descending"
    };
    match multi_fifo_body(mode).await {
        Ok(report) => emit_report(id, &serde_json::to_string(&report).unwrap()),
        Err(error) => {
            emit_report(id,&serde_json::to_string(&json!({"passed":false,"original_error":error,"render_events":event_snapshot().unwrap_or_default(),"native_promise_events":native_calls().unwrap_or_default()})).unwrap());
            panic!("real multiple FIFO failure: {error}");
        }
    }
}
#[wasm_bindgen_test(async)]
async fn original_recipes_serial_control_before_multi_fifo() {
    run_multi_fifo(0).await;
}
#[wasm_bindgen_test(async)]
async fn original_recipes_three_waiters_fifo_ascending() {
    run_multi_fifo(1).await;
}
#[wasm_bindgen_test(async)]
async fn original_recipes_three_waiters_fifo_descending() {
    run_multi_fifo(2).await;
}

fn budget_counts(domain: &DeviceResources) -> Value {
    let s = domain.budget().stats();
    json!({"reservations":s.reservations,"physical_resources":s.physical_resources,"consumers":s.consumers,"submitted_frames":s.submitted_frames,"generation":s.generation,"valid":s.valid})
}
fn creation_tickets(events: &[Value]) -> Vec<Value> {
    events
        .iter()
        .filter(|e| e["event"] == "Stage" && e["stage"] == "Creation")
        .cloned()
        .collect()
}
fn event_order(events: &[Value], event: &Value) -> Result<usize, String> {
    events
        .iter()
        .position(|e| e == event)
        .ok_or("actual event not retained".into())
}
fn verify_queue_epoch(events: &[Value], tickets: &[Value], head: usize) -> Result<(), String> {
    if tickets.len() != 4 {
        return Err("epoch requires four real producer tickets".into());
    }
    for (i, ticket) in tickets.iter().enumerate() {
        let push = events
            .iter()
            .find(|e| e["event"] == "QueuePush" && e["state"] == ticket["state"])
            .ok_or("actual queue push missing")?;
        for field in ["cache", "domain", "index"] {
            if push[field] != ticket[field] {
                return Err("queue push lost ticket identity".into());
            }
        }
        if push["result"] != if i == 0 { "Start" } else { "Queued" }
            || push["active_before"] != usize::from(i != 0)
            || push["head_before"] != head
            || push["head_after"] != head
            || push["len_before"] != i.saturating_sub(1)
            || push["len_after"] != i
        {
            return Err(format!("actual queue admission differs: {push}"));
        }
        let finish = events
            .iter()
            .find(|e| e["event"] == "QueueFinish" && e["previous_state"] == ticket["state"])
            .ok_or("actual FIFO finish missing")?;
        if finish["cache"] != ticket["cache"]
            || finish["previous_index"] != ticket["index"]
            || finish["head_before"] != head + i.min(3)
            || finish["len_before"] != 3 - i
            || finish["len_after"] != if i < 3 { 2 - i } else { 0 }
            || event_order(events, push)? >= event_order(events, finish)?
        {
            return Err(format!("actual queue drain differs: {finish}"));
        }
        if i < 3 {
            if finish["result"] != "Take"
                || finish["next_state"] != tickets[i + 1]["state"]
                || finish["next_index"] != tickets[i + 1]["index"]
                || finish["head_after"] != head + i + 1
                || finish["active_after"] != 1
            {
                return Err("FIFO did not take the exact next ticket".into());
            }
            let next_finish = events
                .iter()
                .find(|e| {
                    e["event"] == "QueueFinish" && e["previous_state"] == tickets[i + 1]["state"]
                })
                .ok_or("next ticket finish missing")?;
            if event_order(events, finish)? >= event_order(events, next_finish)? {
                return Err("FIFO finish ordering changed".into());
            }
        } else if finish["result"] != "Idle"
            || finish["head_after"] != head + 3
            || finish["active_after"] != 0
        {
            return Err("epoch did not drain to Idle".into());
        }
    }
    Ok(())
}
fn verify_actual_execution(
    events: &[Value],
    calls: &[Value],
    tickets: &[Value],
) -> Result<(), String> {
    let begin: Vec<_> = events
        .iter()
        .filter(|e| e["event"] == "NativeCallBegin")
        .collect();
    let end: Vec<_> = events
        .iter()
        .filter(|e| e["event"] == "NativeCallReturn")
        .collect();
    if begin.len() != tickets.len() || end.len() != tickets.len() || calls.len() != tickets.len() {
        return Err("actual native invocation count changed".into());
    }
    for (i, ticket) in tickets.iter().enumerate() {
        for event in [begin[i], end[i]] {
            for key in ["state", "index", "cache", "domain"] {
                if event[key] != ticket[key] {
                    return Err("native invocation did not follow exact live tickets".into());
                }
            }
        }
        if end[i]["result"] != "Ok"
            || calls[i]["result"] != "Ok"
            || calls[i]["entry"] != "trace_main"
            || calls[i]["returnsOriginalPromise"] != true
            || calls[i]["device"] != calls[0]["device"]
            || calls[i]["start"] != i * 2 + 1
            || calls[i]["settle"] != i * 2 + 2
            || event_order(events, begin[i])? >= event_order(events, end[i])?
        {
            return Err("original native Promise execution failed or reordered".into());
        }
        if i > 0 && event_order(events, end[i - 1])? >= event_order(events, begin[i])? {
            return Err("native producers overlapped or overtook".into());
        }
        for (key, expected) in [
            ("CELL_ADVANCED_SURFACE", ticket["index"] == 10),
            ("CELL_SOLID_TRANSPORT", ticket["index"] == 8),
            ("CELL_THIN_TRANSPORT", ticket["index"] == 1),
            ("CELL_COAT_TRANSPORT", ticket["index"] == 2),
        ] {
            let v = calls[i]["constants"]
                .get(key)
                .and_then(Value::as_f64)
                .unwrap_or(0.);
            if v != if expected { 1. } else { 0. } {
                return Err("native descriptor no longer corresponds to original key".into());
            }
        }
        let finish = events
            .iter()
            .find(|e| e["event"] == "QueueFinish" && e["previous_state"] == ticket["state"])
            .ok_or("native producer finish missing")?;
        if event_order(events, end[i])? >= event_order(events, finish)? {
            return Err("producer handed off before original native return".into());
        }
    }
    Ok(())
}
fn verify_cancelled_owners(
    events: &[Value],
    stages: &[Value],
    owners: &[TracePipelinePreparation],
    cancelled: &[usize],
) -> Result<(), String> {
    for &i in cancelled {
        if !owners[i].is_cancelled() || !owners[i].is_settled() {
            return Err("cancelled owner did not reach its terminal state".into());
        }
        if events
            .iter()
            .any(|e| e["event"] == "ReadyLease" && e["interest"] == stages[i]["interest"])
        {
            return Err("cancelled interest incorrectly acquired a Ready lease".into());
        }
    }
    Ok(())
}
fn verify_live_ready(events: &[Value], stages: &[Value]) -> Result<(), String> {
    for stage in stages {
        let ready = events
            .iter()
            .find(|e| e["event"] == "ReadyLease" && e["interest"] == stage["interest"])
            .ok_or("live interest did not acquire real Ready lease")?;
        for key in ["state", "index", "cache", "domain"] {
            if ready[key] != stage[key] {
                return Err("live Ready lease lost source identity".into());
            }
        }
        let end = events
            .iter()
            .find(|e| e["event"] == "NativeCallReturn" && e["state"] == stage["state"])
            .ok_or("Ready producer native return missing")?;
        if event_order(events, end)? >= event_order(events, ready)? {
            return Err("Ready observed before native return".into());
        }
        for other in stages {
            let r = events
                .iter()
                .find(|e| e["event"] == "ReadyLease" && e["interest"] == other["interest"])
                .ok_or("other live Ready missing")?;
            if (r["resource"] == ready["resource"]) != (other["state"] == stage["state"]) {
                return Err(
                    "Ready resource sharing differs from actual producer identities".into(),
                );
            }
        }
    }
    Ok(())
}

// mode0: middle skip + explicit idle restart; mode1: cancel everything and drain;
// mode2: cancel everything then restart before settle; mode3: restart after Idle.
async fn fifo_cancel_body(mode: u8) -> Result<Value, String> {
    let fixture = load_fifo_fixture().await?;
    let domain = device_domain().await?;
    let validation = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let oom = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let internal = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Internal);
    let baseline = budget_counts(&domain);
    spy_install().map_err(js_error)?;
    let _spy = SpyGuard;
    EVENTS.lock().unwrap().clear();
    *LOG_ERROR.lock().unwrap() = None;
    let mut old = vec![PathTracer::prepare_pipeline(
        domain.clone(),
        fixture.inputs[0].input.prepared(),
        TraceAbi::Compact4,
    )?];
    JsFuture::from(js_sys::Promise::resolve(&JsValue::UNDEFINED))
        .await
        .map_err(js_error)?;
    let pending = native_calls()?;
    if pending.len() != 1 || !pending[0]["settle"].is_null() {
        return Err("natural native pending window was not hit; no delay fallback".into());
    }
    for source in [3, 4, 2, 1, 2] {
        old.push(PathTracer::prepare_pipeline(
            domain.clone(),
            fixture.inputs[source].input.prepared(),
            TraceAbi::Compact4,
        )?);
    }
    let requested = event_snapshot()?;
    let stages: Vec<_> = requested
        .iter()
        .filter(|e| e["event"] == "Stage")
        .cloned()
        .collect();
    let initial = creation_tickets(&requested);
    if initial.len() != 4
        || stages.len() != 6
        || stages
            .iter()
            .map(|e| e["index"].as_u64())
            .collect::<Vec<_>>()
            != vec![Some(10), Some(1), Some(2), Some(8), Some(10), Some(8)]
    {
        return Err("original four producers and two same-key interests differ".into());
    }
    for (i, e) in initial.iter().enumerate() {
        if e["cache"] != initial[0]["cache"]
            || e["domain"] != initial[0]["domain"]
            || initial[..i].iter().any(|old| old["state"] == e["state"])
        {
            return Err("initial producer identities changed".into());
        }
    }
    for (i, p) in [(4, 0), (5, 3)] {
        if stages[i]["stage"] != "WaitingJoin"
            || stages[i]["state"] != stages[p]["state"]
            || stages[i]["interest"] == stages[p]["interest"]
        {
            return Err("initial same-key joins differ".into());
        }
    }
    let admitted = budget_counts(&domain);
    let base_r = baseline["reservations"]
        .as_u64()
        .ok_or("baseline count missing")?;
    let base_p = baseline["physical_resources"]
        .as_u64()
        .ok_or("baseline resource count missing")?;
    if admitted["reservations"] != base_r + 10 || admitted["physical_resources"] != base_p + 4 {
        return Err(format!(
            "producer/reader reservation admission differs: {admitted}"
        ));
    }
    let cancelled: Vec<usize> = if mode == 0 { vec![2] } else { (0..6).collect() };
    for &i in &cancelled {
        old[i].cancel();
        if !old[i].is_cancelled() {
            return Err("actual owner cancel was not applied".into());
        }
    }
    let after_cancel = budget_counts(&domain);
    if after_cancel["reservations"] != base_r + if mode == 0 { 9 } else { 4 }
        || after_cancel["physical_resources"] != base_p + 4
    {
        return Err(format!(
            "cancelled reader reservation release differs: {after_cancel}"
        ));
    }
    let still_pending = native_calls()?;
    if still_pending.len() != 1 || !still_pending[0]["settle"].is_null() {
        return Err("original native call finished during synchronous cancellation batch".into());
    }
    for &i in &cancelled {
        if old[i].is_settled() {
            return Err(
                "cancel forged completion while the original producer is still pending".into(),
            );
        }
    }
    let cancellation_marker = json!({"event":"CallerCancelled","event_count":requested.len(),"native_snapshot":still_pending,"owner_indices":cancelled,"is_cancelled":old.iter().map(TracePipelinePreparation::is_cancelled).collect::<Vec<_>>(),"is_settled":old.iter().map(TracePipelinePreparation::is_settled).collect::<Vec<_>>(),"budget":after_cancel});
    let mut fresh = Vec::new();
    let mut checkpoints = Vec::new();
    if mode == 2 {
        // Caller immediately requests the unchanged sources; no event handler,
        // timer or artificial compiler stall constructs these new interests.
        for source in [0, 3, 4, 2] {
            fresh.push(PathTracer::prepare_pipeline(
                domain.clone(),
                fixture.inputs[source].input.prepared(),
                TraceAbi::Compact4,
            )?);
        }
        let rescued = event_snapshot()?;
        let new: Vec<_> = rescued[requested.len()..]
            .iter()
            .filter(|e| e["event"] == "Stage")
            .cloned()
            .collect();
        if new.len() != 4 || rescued.iter().filter(|e| e["event"] == "QueuePush").count() != 4 {
            return Err("pending restart inserted new FIFO producers".into());
        }
        for (e, ticket) in new.iter().zip(&initial) {
            for k in ["state", "index", "cache", "domain"] {
                if e[k] != ticket[k] {
                    return Err("pending restart lost original producer identity".into());
                }
            }
            if e["stage"] != "WaitingJoin"
                || stages.iter().any(|old| old["interest"] == e["interest"])
            {
                return Err("pending restart was not a distinct new waiting interest".into());
            }
        }
        if native_calls()?.len() != 1 || !native_calls()?[0]["settle"].is_null() {
            return Err("pending restart missed original live Promise".into());
        }
        let rescue_budget = budget_counts(&domain);
        if rescue_budget["reservations"] != base_r + 8
            || rescue_budget["physical_resources"] != base_p + 4
        {
            return Err("pending rescue reservation counts changed".into());
        }
        checkpoints.push(json!({"phase":"immediate-pending-restart","stages":new,"budget":budget_counts(&domain),"new_queue_items":0}));
        wait_ready(&mut fresh).await?;
        wait_ready(&mut old).await?;
    } else {
        wait_ready(&mut old).await?;
    }
    let first_events = event_snapshot()?;
    verify_queue_epoch(&first_events, &initial, 0)?;
    verify_cancelled_owners(&first_events, &stages, &old, &cancelled)?;
    let first_executed = if mode == 0 {
        vec![initial[0].clone(), initial[1].clone(), initial[3].clone()]
    } else if mode == 2 {
        initial.clone()
    } else {
        vec![initial[0].clone()]
    };
    verify_actual_execution(&first_events, &native_calls()?, &first_executed)?;
    for ticket in &initial {
        if !first_executed.iter().any(|e| e["state"] == ticket["state"])
            && first_events.iter().any(|e| {
                (e["event"] == "NativeCallBegin" || e["event"] == "NativeCallReturn")
                    && e["state"] == ticket["state"]
            })
        {
            return Err("unwanted queued ticket reached native API".into());
        }
    }
    if mode == 0 {
        verify_live_ready(
            &first_events,
            &stages
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != 2)
                .map(|(_, e)| e.clone())
                .collect::<Vec<_>>(),
        )?;
    }
    if mode == 2 {
        verify_live_ready(
            &first_events,
            &checkpoints[0]["stages"]
                .as_array()
                .ok_or("restart stages missing")?
                .to_vec(),
        )?;
    }
    let first_budget = budget_counts(&domain);
    if first_budget["reservations"] != baseline["reservations"]
        || first_budget["physical_resources"]
            != base_p
                + if mode == 0 {
                    3
                } else if mode == 2 {
                    4
                } else {
                    0
                }
    {
        return Err(format!("post drain ledger counts differ: {first_budget}"));
    }
    checkpoints.push(json!({"phase":"first-epoch-idle","native_calls":native_calls()?,"events":first_events,"budget":first_budget,"cancelled_owners_settled":true,"cancelled_owners_acquired_ready":false}));
    let mut executed = first_executed;
    if mode == 0 || mode == 3 {
        let offset = event_snapshot()?.len();
        if mode == 0 {
            fresh.push(PathTracer::prepare_pipeline(
                domain.clone(),
                fixture.inputs[4].input.prepared(),
                TraceAbi::Compact4,
            )?);
        } else {
            fresh.push(PathTracer::prepare_pipeline(
                domain.clone(),
                fixture.inputs[2].input.prepared(),
                TraceAbi::Compact4,
            )?);
            JsFuture::from(js_sys::Promise::resolve(&JsValue::UNDEFINED))
                .await
                .map_err(js_error)?;
            let p = native_calls()?;
            if p.len() != 2 || !p[1]["settle"].is_null() {
                return Err("new original pending window not hit after Idle restart".into());
            }
            for source in [4, 3, 0] {
                fresh.push(PathTracer::prepare_pipeline(
                    domain.clone(),
                    fixture.inputs[source].input.prepared(),
                    TraceAbi::Compact4,
                )?);
            }
            let p = native_calls()?;
            if p.len() != 2 || !p[1]["settle"].is_null() {
                return Err(
                    "fresh restart original Promise finished during queue admission".into(),
                );
            }
        }
        let restart = event_snapshot()?;
        let new = creation_tickets(&restart[offset..]);
        let expected: Vec<u64> = if mode == 0 {
            vec![2]
        } else {
            vec![8, 2, 1, 10]
        };
        if new.iter().map(|e| e["index"].as_u64()).collect::<Vec<_>>()
            != expected.iter().map(|i| Some(*i)).collect::<Vec<_>>()
            || restart[offset..]
                .iter()
                .any(|e| e["event"] == "Stage" && e["stage"] != "Creation")
        {
            return Err(
                "Idle restart did not create fresh producer tickets in caller order".into(),
            );
        }
        for e in &new {
            if e["cache"] != initial[0]["cache"]
                || e["domain"] != initial[0]["domain"]
                || initial.iter().any(|old| old["state"] == e["state"])
                || stages.iter().any(|old| old["interest"] == e["interest"])
            {
                return Err(
                    "fresh producer ticket aliased a retained cancelled owner or another domain"
                        .into(),
                );
            }
        }
        wait_ready(&mut fresh).await?;
        let all = event_snapshot()?;
        if mode == 3 {
            verify_queue_epoch(&all, &new, 3)?;
        } else {
            let push = all
                .iter()
                .find(|e| e["event"] == "QueuePush" && e["state"] == new[0]["state"])
                .ok_or("Coat restart push missing")?;
            let end = all
                .iter()
                .find(|e| e["event"] == "QueueFinish" && e["previous_state"] == new[0]["state"])
                .ok_or("Coat restart finish missing")?;
            if push["result"] != "Start"
                || push["active_before"] != 0
                || push["head_before"] != 3
                || push["head_after"] != 3
                || push["len_before"] != 0
                || push["len_after"] != 0
                || end["result"] != "Idle"
                || end["head_before"] != 3
                || end["head_after"] != 3
                || end["len_before"] != 0
                || end["len_after"] != 0
                || end["active_after"] != 0
            {
                return Err("middle item's fresh idle restart changed retained head".into());
            }
        }
        executed.extend(new.clone());
        verify_actual_execution(&all, &native_calls()?, &executed)?;
        verify_live_ready(&all, &new)?;
        verify_cancelled_owners(&all, &stages, &old, &cancelled)?;
        checkpoints.push(json!({"phase":"fresh-idle-restart-ready","stages":new,"native_calls":native_calls()?,"budget":budget_counts(&domain)}));
    }
    let recovered_budget = budget_counts(&domain);
    if recovered_budget["reservations"] != baseline["reservations"]
        || recovered_budget["physical_resources"] != base_p + if mode == 1 { 0 } else { 4 }
    {
        return Err("recovered ledger counts did not reach their exact expected state".into());
    }
    let before_jobs = event_snapshot()?;
    let native_before_jobs = native_calls()?;
    let mut raw = Vec::new();
    if mode != 1 {
        for source in &fixture.inputs {
            raw.push(dispatch_original(domain.clone(), source, fixture.held).await?);
        }
    }
    let errors = [
        internal.pop().await,
        oom.pop().await,
        validation.pop().await,
    ];
    if errors.iter().any(Option::is_some) {
        return Err(format!(
            "actual GPU scopes after cancellation/restoration: {errors:?}"
        ));
    }
    if native_calls()?.len() != native_before_jobs.len()
        || event_snapshot()?.len() != before_jobs.len()
    {
        return Err("recovered Jobs introduced an unexpected pipeline preparation".into());
    }
    fixture.verify_originals()?;
    Ok(
        json!({"passed":true,"case":(["middle-cancel-and-idle-restart","all-cancel-drain","all-cancel-pending-restart","all-cancel-idle-restart"][mode as usize]),"abi":"Compact4","queue_depth":3,"active_max":1,"fixture_files":[171,110,53],"project_revisions":[27,19,7],"source_unchanged":true,"full_recipe_unchanged":true,"requests":requested,"cancellation":cancellation_marker,"checkpoints":checkpoints,"baseline_budget":baseline,"admitted_budget":admitted,"recovered_budget":recovered_budget,"render_events":before_jobs,"native_promise_events":native_before_jobs,"gpu_scopes":{"validation":null,"oom":null,"internal":null},"raw":raw,"cancelled_poll_is_not_ready":true,"ledger_is_not_driver_physical_memory":true}),
    )
}
async fn run_fifo_cancel(mode: u8) {
    initialize_logger();
    let id = [
        "cancel-middle",
        "cancel-all",
        "restart-pending",
        "restart-idle",
    ][mode as usize];
    match fifo_cancel_body(mode).await {
        Ok(report) => emit_report(id, &serde_json::to_string(&report).unwrap()),
        Err(error) => {
            emit_report(id,&serde_json::to_string(&json!({"passed":false,"original_error":error,"render_events":event_snapshot().unwrap_or_default(),"native_promise_events":native_calls().unwrap_or_default()})).unwrap());
            panic!("actual FIFO cancellation failure: {error}");
        }
    }
}
#[wasm_bindgen_test(async)]
async fn original_fifo_middle_cancel_then_idle_restart() {
    run_fifo_cancel(0).await;
}
#[wasm_bindgen_test(async)]
async fn original_fifo_all_cancel_then_drain() {
    run_fifo_cancel(1).await;
}
#[wasm_bindgen_test(async)]
async fn original_fifo_all_cancel_then_pending_restart() {
    run_fifo_cancel(2).await;
}
#[wasm_bindgen_test(async)]
async fn original_fifo_all_cancel_then_idle_restart() {
    run_fifo_cancel(3).await;
}
