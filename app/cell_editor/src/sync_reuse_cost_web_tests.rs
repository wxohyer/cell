//! E5b real App/VM cost samples over the exact formally saved Native project.
//! Test-only, read-only Project adapter; no window, author writer, or production telemetry.
use crate::{
    application_run::ApplicationRun,
    application_runtime_host::ApplicationRuntimeHost,
    frozen_function_input::FunctionExecutionApprovals,
    run_compile::{PreparedRunInput, prepare_run},
    run_input::{RunReadPolicy, resolve_asset},
    runtime_ui_host::RuntimeUiHost,
};
use cell_blueprint_function_wasm::sync_execution::{ReuseMode, Statistics};
use cell_id::NamespacedIdGenerator;
use cell_permission::{PrincipalContext, PrincipalId};
use cell_project::*;
use cell_storage::{MemoryStorage, OperationContext, Storage, StorageScheme, VirtualPath};
use db::{AssetId, ProjectId, ProjectManifest, ResourceCatalog};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{rc::Rc, sync::Arc, time::Duration};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);
#[wasm_bindgen(inline_js = r#"
export function cellReuseFixtureUrl() { return globalThis.__cellSyncReuseFixtureUrl ?? 'http://127.0.0.1:18220/fixture.json'; }
export async function cellReuseFetch(url,base,limit) {
 const r=await fetch(new URL(url,base),{cache:'no-store'});if(!r.ok)throw new Error(`fixture HTTP ${r.status}`);
 if(Number(r.headers.get('content-length'))>limit)throw new Error('HTTP fixture byte budget');
 const reader=r.body.getReader();const chunks=[];let size=0;
 for(;;){const {value,done}=await reader.read();if(done)break;size+=value.byteLength;
 if(size>limit||chunks.length>=4096){await reader.cancel();throw new Error('HTTP fixture byte/chunk budget');}chunks.push(value);}
 const out=new Uint8Array(size);let at=0;for(const chunk of chunks){out.set(chunk,at);at+=chunk.byteLength;}return out;
}
export function cellReuseFrame() {return new Promise(resolve=>requestAnimationFrame(()=>resolve()));}
export function cellReuseReport(text) {globalThis.m6e5bAppCostReport=text;console.log('M6E5B_APP_REPORT='+text);const pre=document.createElement('pre');pre.id='m6e5b-app-report';pre.textContent=text;document.body.appendChild(pre);}
"#)]
extern "C" {
    #[wasm_bindgen(js_name=cellReuseFixtureUrl)]
    fn fixture_url() -> String;
    #[wasm_bindgen(catch, js_name=cellReuseFetch)]
    async fn fetch(url: &str, base: &str, limit: usize) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name=cellReuseFrame)]
    fn next_frame() -> js_sys::Promise;
    #[wasm_bindgen(js_name=cellReuseReport)]
    fn emit_report(text: &str);
}
fn js_error(e: JsValue) -> String {
    format!("{e:?}")
}
fn command_error(e: ProjectCommandError) -> ProjectSessionPortError {
    ProjectSessionPortError::from_command("E5b readonly fixture", e.code, e.message)
}
fn readonly() -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        ProjectSessionErrorCode::ReadOnly,
        "E5b readonly fixture",
        "cost test cannot mutate author state",
    )
}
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
struct FixtureFile {
    path: String,
    sha256: String,
    bytes: usize,
    url: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    schema_id: String,
    schema_version: u32,
    native_report_sha256: String,
    identity: Value,
    source: Value,
    root_asset: AssetId,
    input_variable: blueprint_editor::VariableId,
    files: Vec<FixtureFile>,
}
async fn read(url: &str, base: &str, bound: usize) -> Result<Vec<u8>, String> {
    let value = fetch(url, base, bound).await.map_err(js_error)?;
    let array = js_sys::Uint8Array::new(&value);
    if array.length() as usize > bound {
        return Err("HTTP fixture byte budget".into());
    }
    Ok(array.to_vec())
}
async fn load() -> Result<(Fixture, Rc<ProjectReader>, Vec<(VirtualPath, String)>), String> {
    let url = fixture_url();
    let fixture: Fixture =
        serde_json::from_slice(&read(&url, &url, 512 * 1024).await?).map_err(|e| e.to_string())?;
    if fixture.schema_id != "cell.app_sync_reuse_fixture"
        || fixture.schema_version != 1
        || fixture.files.is_empty()
        || fixture.files.len() > 512
    {
        return Err("fixture schema/count".into());
    }
    let archive = read("identity.cellfn", &url, 16 * 1024 * 1024 + 256 * 1024).await?;
    if format!("sha256:{:x}", Sha256::digest(&archive))
        != fixture.identity["archive_sha256"]
            .as_str()
            .ok_or("archive identity absent")?
    {
        return Err("retained exact Native archive differs".into());
    }
    let storage = MemoryStorage::default().with_read_only_scheme(StorageScheme::Project);
    let mut checks = Vec::new();
    let mut total = 0usize;
    let mut manifest = None;
    for file in &fixture.files {
        if file
            .path
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..")
            || file.path.contains('\\')
        {
            return Err("unsafe fixture path".into());
        }
        let path =
            VirtualPath::new(StorageScheme::Project, &file.path).map_err(|e| e.to_string())?;
        if checks.iter().any(|(p, _)| p == &path) {
            return Err("duplicate fixture path".into());
        }
        total = total
            .checked_add(file.bytes)
            .ok_or("fixture size overflow")?;
        if total > 32 * 1024 * 1024 {
            return Err("fixture total byte budget".into());
        }
        let bytes = read(&file.url, &url, file.bytes).await?;
        if bytes.len() != file.bytes || format!("{:x}", Sha256::digest(&bytes)) != file.sha256 {
            return Err(format!("fixture bytes differ: {}", file.path));
        }
        if file.path == "project.json" {
            manifest =
                Some(serde_json::from_slice::<ProjectManifest>(&bytes).map_err(|e| e.to_string())?);
        }
        checks.push((path.clone(), file.sha256.clone()));
        storage
            .insert_read_only(path, bytes)
            .map_err(|e| e.to_string())?;
    }
    let manifest = manifest.ok_or("project manifest absent")?;
    let principal = PrincipalContext::new(
        NamespacedIdGenerator::new(manifest.project_id.into_raw())
            .derive::<PrincipalId>("desktop-local-owner"),
    );
    let mut core =
        ProjectResourceSession::open_with_system_ids(storage, ProjectAccessMode::ReadOnly)
            .await
            .map_err(|e| e.to_string())?;
    let adapters: Vec<Arc<dyn ProjectDomainAdapter>> = vec![
        Arc::new(blueprint_editor::BlueprintProjectAdapter::new()),
        Arc::new(blueprint_editor::BlueprintLibraryProjectAdapter::new()),
        Arc::new(blueprint_editor::FunctionPackageProjectAdapter),
        Arc::new(ui_editor::UiProjectAdapter::new()),
    ];
    for adapter in adapters {
        core.register_domain_adapter(adapter)
            .map_err(|e| e.to_string())?;
    }
    Ok((
        fixture,
        Rc::new(ProjectReader {
            core,
            manifest,
            principal,
        }),
        checks,
    ))
}
fn verify_author(
    reader: &ProjectReader,
    checks: &[(VirtualPath, String)],
    catalog: &ResourceCatalog,
    history: &ProjectHistoryState,
    revision: ProjectRevision,
) -> Result<(), String> {
    if reader.core.revision() != revision
        || &reader.core.state().catalog != catalog
        || &reader.core.history_state() != history
        || reader.core.has_uncommitted_changes()
    {
        return Err("Project authority changed".into());
    }
    for (path, hash) in checks {
        let bytes = reader
            .core
            .storage()
            .read(path, &OperationContext::default())
            .map_err(|e| e.to_string())?;
        if format!("{:x}", Sha256::digest(&bytes)) != *hash {
            return Err(format!("author bytes changed: {path}"));
        }
    }
    Ok(())
}
struct Rig {
    run: ApplicationRun,
    host: ApplicationRuntimeHost,
    first: bool,
    advance: crate::library_diagnostics::LibraryAdvanceDriver,
    last_scope: Option<blueprint::InvocationScope>,
}
impl Rig {
    fn new(input: Arc<PreparedRunInput>) -> Result<Self, String> {
        let ui = RuntimeUiHost::new(
            input.clone(),
            eui::WidgetFactoryRegistry::default(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            eui::Theme::default(),
        );
        let mut host = ApplicationRuntimeHost::new(input.clone(), ui).map_err(|e| e.to_string())?;
        let run = ApplicationRun::start(input, &mut host).map_err(|e| e.to_string())?;
        Ok(Self {
            run,
            host,
            first: true,
            advance: Default::default(),
            last_scope: None,
        })
    }
    fn call(
        &mut self,
        index: usize,
        mode: &str,
        variable: blueprint_editor::VariableId,
    ) -> Result<Value, String> {
        let input = index as f64 + 0.125;
        let identity = (
            self.run.observe().run,
            self.run.root_owner(),
            self.run.root_instance().ok_or("root instance absent")?,
        );
        self.run
            .session_mut()
            .set_variable(identity.2, variable, blueprint::Value::Float(input))
            .map_err(|e| e.to_string())?;
        if !self.first {
            self.run
                .session_mut()
                .start_startup(identity.2)
                .map_err(|e| e.to_string())?;
        }
        self.first = false;
        self.advance.begin_frame();
        let epoch = self.advance.work_epoch().ok_or("driver epoch absent")?;
        self.host.begin_library_advance_for_epoch(epoch);
        let at = web_time::Instant::now();
        let tick = self.run.tick(Duration::ZERO, &mut self.host);
        let advance_ms = at.elapsed().as_secs_f64() * 1000.0;
        let snapshot = self.host.library_advance_snapshot_for_test();
        self.host.begin_library_advance_for_epoch(epoch);
        let not_renewed = self.host.library_advance_snapshot_for_test() == snapshot;
        self.advance.end_frame();
        tick.map_err(|e| e.to_string())?;
        let observation = self.run.observe();
        let outputs = self
            .host
            .take_outputs()
            .into_iter()
            .filter(|o| o.message.channel == blueprint::RuntimeMessageChannel::Console)
            .collect::<Vec<_>>();
        if observation.state != cell_runtime::RunState::Running
            || !observation.diagnostics.is_empty()
            || observation.tasks != 0
            || observation.queued_events != 0
            || self.host.pending_external_library_tasks() != 0
            || !not_renewed
        {
            return Err(format!(
                "real App call rejected: state={:?} diagnostics={:?} outputs={outputs:?} same_epoch_no_renew={not_renewed}",
                observation.state, observation.diagnostics
            ));
        }
        if (
            observation.run,
            self.run.root_owner(),
            self.run.root_instance().ok_or("root lost")?,
        ) != identity
            || outputs.len() != 1
        {
            return Err(format!("App identity/output mismatch: {outputs:?}"));
        }
        let scope = outputs[0].message.scope;
        if (scope.run, scope.owner, scope.instance) != identity
            || self
                .last_scope
                .is_some_and(|p| p.invocation == scope.invocation || p.task == scope.task)
        {
            return Err("App call scope reused or retargeted".into());
        }
        self.last_scope = Some(scope);
        let actual = outputs[0]
            .message
            .text
            .parse::<f64>()
            .map_err(|e| e.to_string())?;
        if actual.to_bits() != input.to_bits() {
            return Err("independent finite identity IEEE754 oracle differs".into());
        }
        let m = self
            .host
            .sync_last_metrics()
            .ok_or("accepted call metrics absent")?;
        Ok(
            json!({"index":index,"mode":mode,"warmup":index==0,"passed":true,"input_bits":format!("{:016x}",input.to_bits()),"expected_bits":format!("{:016x}",input.to_bits()),"actual_bits":format!("{:016x}",actual.to_bits()),"instance_id":m.instance_id,"reused":m.reused,"total_ms":m.total.as_secs_f64()*1000.0,"instantiate_ms":m.instantiate.as_secs_f64()*1000.0,"execution_ms":m.execution.as_secs_f64()*1000.0,"advance_ms":advance_ms,"gas_used":m.gas_used,"initialization_units":m.initialization_units,"initialization_remaining":m.initialization_remaining,"gas_remaining":m.gas_remaining,"output_remaining_bytes":m.output_remaining_bytes}),
        )
    }
    fn stats(&self) -> Statistics {
        self.host.sync_instance_statistics()
    }
    fn stop(&mut self) {
        self.run.stop(&mut self.host);
    }
}
fn stats(s: Statistics) -> Value {
    json!({"created":s.instances_created,"reused":s.instances_reused,"discarded":s.instances_discarded,"completed":s.calls_completed,"idle":s.idle_instances})
}
async fn run() -> Result<Value, String> {
    let (fixture, reader, checks) = load().await?;
    let before_catalog = reader.core.state().catalog.clone();
    let before_history = reader.core.history_state();
    let revision = reader.core.revision();
    let frozen = resolve_asset(
        reader.as_ref(),
        fixture.root_asset,
        revision,
        RunReadPolicy::ConfirmedAuthor,
        Default::default(),
        Default::default(),
    )
    .await
    .map_err(|e| e.to_string())?;
    let mut input = prepare_run(Arc::new(frozen), &blueprint::builtin_operation_specs())?;
    if input.entry != crate::run_compile::RunEntryKind::Ui {
        return Err("same saved UI entry required".into());
    }
    let mut approvals = FunctionExecutionApprovals::default();
    for entry in input.library_catalog.iter() {
        if let cell_blueprint_function::ImplementationRef::Wasm { package_digest, .. } =
            &entry.reference.implementation
        {
            approvals.approve(reader.manifest.project_id, package_digest)?;
        }
    }
    let (tasks, mut sync) = crate::frozen_function_input::prepare_functions_with_sync(
        &input,
        reader.as_ref(),
        &approvals.for_project(reader.manifest.project_id),
        Default::default(),
    )
    .await?;
    if sync.implementations.len() != 1 {
        return Err("one exact synchronous implementation required".into());
    }
    let implementation = &sync.implementations[0];
    let source =
        serde_json::to_value(implementation.entry.package_source).map_err(|e| e.to_string())?;
    let cert = &implementation.certificate;
    if source != fixture.source
        || cert.binding_digest()
            != fixture.identity["certificate_binding"]
                .as_str()
                .ok_or("certificate identity absent")?
        || cert.original_package_digest()
            != fixture.identity["package_digest"]
                .as_str()
                .ok_or("package identity absent")?
        || format!("sha256:{:x}", Sha256::digest(cert.original_bytes()))
            != fixture.identity["module_digest"]
                .as_str()
                .ok_or("module identity absent")?
    {
        return Err("prepared original release/source differs".into());
    }
    sync.reuse_mode = ReuseMode::Fresh;
    input.function_libraries = Arc::new(tasks);
    input.sync_functions = Arc::new(sync);
    let fresh_input = Arc::new(input);
    // Share only certified immutable code, never a Run/owner/grant/frame/instance.
    let mut reuse = crate::run_compile::prepare_run(
        fresh_input.frozen.clone(),
        &blueprint::builtin_operation_specs(),
    )?;
    reuse.function_libraries = fresh_input.function_libraries.clone();
    let mut sync = (*fresh_input.sync_functions).clone();
    sync.reuse_mode = ReuseMode::QualifiedOneSlot;
    reuse.sync_functions = Arc::new(sync);
    if !Arc::ptr_eq(
        &fresh_input.sync_functions.implementations[0].code,
        &reuse.sync_functions.implementations[0].code,
    ) {
        return Err("immutable compiled code differs".into());
    }
    let mut fresh = Rig::new(fresh_input)?;
    let mut reuse = Rig::new(Arc::new(reuse))?;
    let mut rows = Vec::new();
    'samples: for index in 0..6 {
        for mode in if index % 2 == 0 {
            ["fresh", "reuse"]
        } else {
            ["reuse", "fresh"]
        } {
            // Each sample uses the real driver epoch after a separate browser RAF.
            JsFuture::from(next_frame()).await.map_err(js_error)?;
            let rig = if mode == "fresh" {
                &mut fresh
            } else {
                &mut reuse
            };
            match rig.call(index, mode, fixture.input_variable) {
                Ok(row) => rows.push(row),
                Err(error) => {
                    let value = index as f64 + 0.125;
                    rows.push(json!({"index":index,"warmup":index==0,"mode":mode,"passed":false,"input_bits":format!("{:016x}",value.to_bits()),"expected_bits":format!("{:016x}",value.to_bits()),"error":error}));
                    break 'samples;
                }
            }
            verify_author(&reader, &checks, &before_catalog, &before_history, revision)?;
        }
    }
    let passed = rows.len() == 12 && rows.iter().all(|r| r["passed"] == true);
    let report = json!({"schema_id":"cell.app_sync_reuse_compare","schema_version":1,"stage":"M6E4-candidate-unmeasured","cost_plan":"M6E5b-app-pair-v1","passed":passed,"platform":"Browser","user_agent":web_sys::window().ok_or("window absent")?.navigator().user_agent().map_err(js_error)?,"identity":fixture.identity,"source":fixture.source,"root_asset":fixture.root_asset,"input_variable":fixture.input_variable,"native_report_sha256":fixture.native_report_sha256,"warmup":1,"samples_per_mode":5,"advance_wall_ms":4,"instruction_budget":8192,"poll_interval":256,"epoch_anchor":"once-per-driver-epoch","budget_initial":{"initialization_units":512000000,"gas":1000000,"output_bytes":8192},"rows":rows,"instances":{"fresh":stats(fresh.stats()),"reuse":stats(reuse.stats())},"scope":"test-only real AppHost/VM over exact read-only saved Project; timing excludes prepare/compile, RAF wait and output verification; no physical GUI or release benefit claim"});
    fresh.stop();
    reuse.stop();
    verify_author(&reader, &checks, &before_catalog, &before_history, revision)?;
    Ok(report)
}
#[wasm_bindgen_test(async)]
async fn actual_web_app_fresh_and_qualified_cost_same_saved_release() {
    let report = match run().await {
        Ok(report) => report,
        Err(error) => {
            json!({"schema_id":"cell.app_sync_reuse_compare","schema_version":1,"cost_plan":"M6E5b-app-pair-v1","platform":"Browser","passed":false,"error":error})
        }
    };
    emit_report(&serde_json::to_string(&report).unwrap());
    assert_eq!(
        report["passed"], true,
        "first App failure retained in M6E5B_APP_REPORT"
    );
}
