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
    let url = fixture_url();
    let text = fixture_text(&url)
        .await
        .map_err(js_error)?
        .as_string()
        .ok_or("fixture response is not a string")?;
    if text.len() > 8 * 1024 * 1024 {
        return Err("fixture manifest exceeds 8 MiB".into());
    }
    let fixture: Fixture =
        serde_json::from_str(&text).map_err(|e| format!("original fixture parser error: {e}"))?;
    if fixture.project != "AdvancedMaterialsEnabled.cell" || fixture.files.len() != 171 {
        return Err("fixture must be exact enabled171 schema".into());
    }
    let storage = MemoryStorage::default().with_read_only_scheme(StorageScheme::Project);
    let mut checks = Vec::with_capacity(171);
    let mut total = 0usize;
    let mut manifest = None;
    for f in fixture.files {
        let path = VirtualPath::new(StorageScheme::Project, &f.path).map_err(|e| e.to_string())?;
        if checks.iter().any(|(p, _)| p == &path) {
            return Err("duplicate fixture path".into());
        }
        let raw = fixture_file(&f.url, &url).await.map_err(js_error)?;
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
    if core.revision().value() != 27 {
        return Err("fixture Head must remain PR27".into());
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
    if reader.core.revision().value() != 27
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
    let port: ProjectSessionHandle = reader.clone();
    let catalog = reader.core.state().catalog.clone();
    let project = reader.manifest.project_id;
    let revision = reader.core.revision();
    let cache = Arc::new(scene_editor::resource_cache::ResourceCache::default());
    let mut all = Vec::new();
    let mut retained = 0u64;
    for name in ["AnisotropicMetal", "ClothSheen", "Subsurface"] {
        let asset = catalog
            .assets
            .values()
            .find(|a| a.path.as_str() == format!("{name}.cellrenderrecipe"))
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
        if p.output.size != [128, 128]
            || p.output.samples_per_pixel != 64
            || p.output.batch_pixels != 4096
            || p.trace.seed != 0
            || p.trace.max_bounces != 32
            || p.trace.diffuse_bounces != 32
            || p.trace.glossy_bounces != 32
            || p.trace.roulette_start != 32
            || p.trace.sampling != cell_3d::render_recipe::RecipeSampling::Sobol4
            || p.output.denoise != cell_3d::render_recipe::RecipeDenoise::Off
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
            return Err("three original inputs exceed 512MiB bound".into());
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
    if job.width != 128 || job.height != 128 || job.target_spp != 64 {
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
    if image.width != 128 || image.height != 128 || image.samples.iter().any(|n| *n != 64) {
        return Err(
            "actual raw readback does not contain the original 64 samples per pixel".into(),
        );
    }
    let raw: Vec<u8> = image
        .pixels
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    Ok(
        json!({"recipe":source.name,"width":image.width,"height":image.height,"spp":64,"seed":source.input.settings().seed,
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
async fn run_case(queued: bool) {
    static INITIALIZED: std::sync::Once = std::sync::Once::new();
    INITIALIZED.call_once(|| {
        log::set_logger(&LOGGER).expect("exclusive acceptance test logger");
        log::set_max_level(log::LevelFilter::Debug);
    });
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
