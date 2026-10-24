//! Opt-in read amplification experiment. All author writes use the product Provider/Session.
//! A has no Window/Widget. B is driven by the live CellEditor in `ui::read_scale_benchmark`.
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_perf::allocation::{AllocationSnapshot, AllocationWindow};
use cell_project::*;
use cell_semantics::{
    SemanticActionRequest, SemanticName, SemanticPath, SemanticRef, SemanticValue,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc};
use ui_editor::{UiNodeId, UiProjectAdapter, layout_document::*};
use web_time::Instant;

pub const CONFIG_SCHEMA: &str = "cell.qa.read-scale.config";
pub const REPORT_SCHEMA: &str = "cell.qa.read-scale.report";
pub const FIXTURE_SCHEMA: &str = "cell.qa.read-scale.fixture";
pub const TEXT_A: &str = "READ-A00";
pub const TEXT_B: &str = "READ-B00";
pub const BATCH: usize = 25;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub schema_id: String,
    pub schema_version: u32,
    pub run_id: String,
    pub path: String,
    pub round: u32,
    pub nodes: usize,
    pub project_name: String,
    /// Native absolute .cell destination; browser uses a new project in IndexedDB.
    pub project_path: Option<String>,
    /// Native report destination. Web publishes the same JSON to a page-owned global.
    pub output_path: Option<String>,
    #[serde(default = "default_samples")]
    pub samples: usize,
    #[serde(default = "default_warmup")]
    pub warmup: usize,
    /// Hold after initial/final live proof, so a controller can capture a real screenshot.
    #[serde(default)]
    pub visual_hold_ms: u32,
}
fn default_samples() -> usize {
    100
}
fn default_warmup() -> usize {
    20
}
impl Config {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_id != CONFIG_SCHEMA
            || self.schema_version != 1
            || !matches!(self.path.as_str(), "A" | "B")
            || !matches!(self.nodes, 32 | 256 | 1024)
            || !(1..=4).contains(&self.round)
            || self.samples != 100
            || self.warmup != 20
            || self.run_id.is_empty()
            || self.run_id.len() > 128
            || !self
                .run_id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            || self.project_name != "Read Scale"
            || self.visual_hold_ms > 120_000
        {
            return Err(
                "read-scale config identity, bounds or registered 100/20 protocol differs".into(),
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        for path in [self.project_path.as_deref(), self.output_path.as_deref()] {
            let path = path.ok_or("Native project_path/output_path required")?;
            if path.len() > 4096
                || std::path::Path::new(path)
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
                || !std::path::Path::new(path).is_absolute()
                || ![
                    "/Volumes/App/codex/cell-read-amplification-2026-10-24",
                    "/Volumes/App/codex/cell-ui-allocation-hotspots-2026-10-24",
                ]
                .iter()
                .any(|root| std::path::Path::new(path).starts_with(root))
            {
                return Err("benchmark output must stay in the task artifact directory".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fixture {
    pub schema_id: String,
    pub schema_version: u32,
    pub locator: ProjectLocator,
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    pub root: UiNodeId,
    pub target: UiNodeId,
    pub hidden: UiNodeId,
    pub nodes: usize,
    pub canonical_bytes: usize,
    pub canonical_hash: db::BlobId,
    pub initial_history: ProjectHistoryState,
    pub initial_lifecycle: ProjectSessionLifecycleStatus,
    pub creation_commands: Vec<String>,
}

pub(crate) fn document(nodes: usize) -> Result<(LayoutDocument, UiNodeId, UiNodeId), String> {
    if !matches!(nodes, 32 | 256 | 1024) {
        return Err("unsupported fixture scale".into());
    }
    let mut root = UiLayoutNode::new("OverlayPanel");
    root.name = "root".into();
    let mut target = UiLayoutNode::new("Label");
    target.name = "visible-label".into();
    target.text = TEXT_A.into();
    target.attributes.insert("font-size".into(), "24".into());
    let mut hidden = UiLayoutNode::new("OverlayPanel");
    hidden.name = "hidden-content".into();
    hidden.visible = false;
    let slot = |width, height, margin| StoredSlot::Overlay {
        item: StoredItemLayout {
            width: StoredLength::Pixels(width),
            height: StoredLength::Pixels(height),
            margin,
            ..Default::default()
        },
        horizontal: StoredAlign::Start,
        vertical: StoredAlign::Start,
    };
    root.children.push(ChildLink {
        public_slot: None,
        child: target.id,
        slot: slot(420., 80., [24., 24., 0., 0.]),
    });
    root.children.push(ChildLink {
        public_slot: None,
        child: hidden.id,
        slot: slot(100., 24., [0.; 4]),
    });
    let target_id = target.id;
    let hidden_id = hidden.id;
    let mut doc = LayoutDocument::new("Read Scale", root);
    doc.nodes.insert(target_id, target);
    for index in 0..nodes - 3 {
        let mut leaf = UiLayoutNode::new("Label");
        leaf.name = format!("leaf{index:04}");
        // Empty text keeps the real rendered glyph set independent of invisible N.
        hidden.children.push(ChildLink {
            public_slot: None,
            child: leaf.id,
            slot: slot(100., 24., [0.; 4]),
        });
        doc.nodes.insert(leaf.id, leaf);
    }
    doc.nodes.insert(hidden_id, hidden);
    Ok((doc, target_id, hidden_id))
}

pub(crate) async fn provider(config: &Config) -> Result<Arc<dyn ProjectStoreProvider>, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        Ok(Arc::new(DesktopProjectStoreProvider::with_user_state_root(
            std::path::Path::new(config.project_path.as_ref().ok_or("project path missing")?)
                .parent()
                .ok_or("project parent missing")?
                .join("user-state"),
        )))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = config;
        Ok(Arc::new(
            WebProjectStoreProvider::open()
                .await
                .map_err(|e| e.to_string())?,
        ))
    }
}

/// Same command count at every N. No direct Content/Head/object/recovery writes.
pub(crate) async fn create_fixture(config: &Config) -> Result<Fixture, String> {
    config.validate()?;
    let provider = provider(config).await?;
    #[cfg(not(target_arch = "wasm32"))]
    let locator = Some(ProjectLocator::DesktopPath(
        config
            .project_path
            .as_ref()
            .ok_or("project path missing")?
            .into(),
    ));
    #[cfg(target_arch = "wasm32")]
    let locator = None;
    let result = crate::project_lifecycle_service::execute_create(
        provider.as_ref(),
        ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: config.project_name.clone(),
            locator: locator.clone(),
        }),
    )
    .await;
    let session = match result.outcome {
        ProjectLifecycleOutcome::Created(session) => session,
        ProjectLifecycleOutcome::Rejected(error) | ProjectLifecycleOutcome::Unknown(error) => {
            return Err(error.to_string());
        }
        _ => return Err("fixture create not conclusively Created; never retry Create".into()),
    };
    let project = session.manifest().project_id;
    let locator = locator.unwrap_or(ProjectLocator::BrowserProject(project));
    let created = session
        .execute_command(
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "ReadScale.eui".into(),
                kind: db::AssetKind::Custom("ui".into()),
            },
            "创建读取对照 UI".into(),
        )
        .await
        .map_err(|e| e.to_string())?;
    require_applied(&created)?;
    let catalog = session.current_catalog().map_err(|e| e.to_string())?;
    if catalog.assets.len() != 1 {
        return Err("fixture must have exactly one owning UI asset".into());
    }
    let asset = *catalog.assets.keys().next().ok_or("created UI absent")?;
    let (doc, target, hidden) = document(config.nodes)?;
    let bytes = UiProjectAdapter::new()
        .encode_layout(&doc)
        .map_err(|e| e.to_string())?;
    let canonical_bytes = bytes.len();
    let canonical_hash = db::BlobId::for_bytes(&bytes);
    let root = doc.root;
    let replaced = session
        .execute_command(
            ProjectCommand::ReplaceAssetContent {
                asset,
                role: "content".into(),
                bytes,
            },
            "导入读取对照正文".into(),
        )
        .await
        .map_err(|e| e.to_string())?;
    require_applied(&replaced)?;
    let saved = session
        .execute_command(ProjectCommand::SaveAll, "保存读取对照基线".into())
        .await
        .map_err(|e| e.to_string())?;
    require_applied(&saved)?;
    drop(session);
    crate::session_api::configure_product_migration_provider(provider.as_ref())
        .map_err(|e| e.to_string())?;
    let command_id = SystemIdGenerator.generate();
    let plan = provider
        .plan_project_format_migration(locator.clone(), command_id)
        .await
        .map_err(|e| e.to_string())?;
    let migration = ProjectLifecycleCommands::trusted_local(provider.as_ref())
        .execute(ProjectLifecycleRequest::migrate_format(
            ProjectFormatMigrationRequest {
                locator: locator.clone(),
                plan,
            },
        ))
        .await;
    if !matches!(migration.outcome, ProjectLifecycleOutcome::Migrated(_)) {
        return Err("fixture upgrade not conclusive; never retry migration".into());
    }
    let session = provider
        .open_project(locator.clone(), ProjectAccessMode::Writable)
        .await
        .map_err(|e| e.to_string())?;
    crate::session_api::configure_product_session(session.as_ref()).map_err(|e| e.to_string())?;
    let initial_history = session.history_state().map_err(|e| e.to_string())?;
    let initial_lifecycle = lifecycle(session.as_ref())?;
    if !initial_lifecycle.fully_published {
        return Err("fixture cold reopen not fully published".into());
    }
    Ok(Fixture {
        schema_id: FIXTURE_SCHEMA.into(),
        schema_version: 1,
        locator,
        project,
        asset,
        root,
        target,
        hidden,
        nodes: config.nodes,
        canonical_bytes,
        canonical_hash,
        initial_history,
        initial_lifecycle,
        creation_commands: vec![
            "project.create".into(),
            "CreateAsset".into(),
            "ReplaceAssetContent".into(),
            "SaveAll".into(),
            "MigrateFormat".into(),
        ],
    })
}
fn require_applied(result: &ProjectCommandResult) -> Result<(), String> {
    if matches!(
        result.status,
        ProjectCommandStatus::Applied | ProjectCommandStatus::Validated
    ) {
        Ok(())
    } else {
        Err(format!("command not applied: {result:?}"))
    }
}
pub(crate) fn lifecycle(
    session: &dyn ProjectSessionPort,
) -> Result<ProjectSessionLifecycleStatus, String> {
    session
        .query_session_lifecycle(
            session.manifest().project_id,
            session
                .current_project_revision()
                .map_err(|e| e.to_string())?,
            session.edit_cursor().map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
}
pub(crate) fn property_command(
    asset: db::AssetId,
    target: UiNodeId,
    revision: u64,
    index: usize,
) -> ProjectCommand {
    ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: SemanticRef::document_path(
                name("ui.widget"),
                asset.into_raw(),
                SemanticPath::new(format!("ui/widget/{target}")).expect("UI path"),
            ),
            operation: name("ui.property_set"),
            arguments: BTreeMap::from([
                (name("ui.property_name"), SemanticValue::Text("text".into())),
                (
                    name("ui.property_value"),
                    SemanticValue::Text(text(index).into()),
                ),
            ]),
            expected_revision: Some(revision),
            dry_run: false,
        },
    }
}
fn name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("registered semantic name")
}
pub(crate) fn text(index: usize) -> &'static str {
    if index % 2 == 0 { TEXT_B } else { TEXT_A }
}

#[derive(Serialize)]
pub(crate) struct ForegroundFocusEvidence {
    pub at_dispatch: bool,
    pub all_observed_pending_updates: bool,
    pub at_endpoint_consumption: bool,
    pub observed_pending_updates: u64,
}

#[derive(Serialize)]
pub(crate) struct Sample {
    pub index: usize,
    pub command_id: ProjectCommandId,
    pub from: ProjectEditCursor,
    pub to: ProjectEditCursor,
    pub root: Option<ProjectDocumentRootId>,
    pub wall_ms: f64,
    pub allocation: AllocationSnapshot,
    pub work_before: crate::authoring_diagnostics::ReadScaleWorkSnapshot,
    pub work_after: crate::authoring_diagnostics::ReadScaleWorkSnapshot,
    pub history: ProjectHistoryState,
    pub lifecycle_before: ProjectSessionLifecycleStatus,
    pub lifecycle_after: ProjectSessionLifecycleStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foreground_focus: Option<ForegroundFocusEvidence>,
    #[cfg(feature = "allocation-diagnostics")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stack_details: Option<crate::allocation_diagnostics::StackDetails>,
}
#[derive(Serialize)]
pub(crate) struct Report {
    pub schema_id: &'static str,
    pub schema_version: u32,
    pub config: Config,
    pub platform: &'static str,
    pub scope: &'static str,
    pub fixture: Fixture,
    pub cold: Value,
    pub samples: Vec<Sample>,
    pub batches: Vec<Value>,
    pub maintenance: Vec<Value>,
    pub visible_proofs: Vec<Value>,
    pub quantiles: Value,
    pub complete: bool,
    pub limitations: Vec<String>,
    pub invalid_samples: Vec<Value>,
    #[cfg(feature = "allocation-diagnostics")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<crate::allocation_diagnostics::Provenance>,
}
impl Report {
    pub(crate) fn new(config: Config, fixture: Fixture, cold: Value) -> Self {
        Self {
        #[cfg(feature="allocation-diagnostics")]
        diagnostic:crate::allocation_diagnostics::provenance(),
        schema_id:REPORT_SCHEMA,schema_version:1,
        platform:if cfg!(target_arch="wasm32"){"web_chrome_rust_allocator"}else{"native_rust_allocator"},
        scope:if config.path=="A"{"constructed_envelope_to_accept_receipt_core_prepare_included_no_window_widget"}else{"submit_inspector_field_including_field_validation_lowering_to_ui_update_complete_existing_diagnostics_included"},
        config,fixture,cold,invalid_samples:Vec::new(),samples:Vec::with_capacity(100),batches:Vec::with_capacity(4),maintenance:Vec::with_capacity(8),visible_proofs:Vec::with_capacity(2),quantiles:Value::Null,complete:false,
        limitations:vec!["Rust global allocator only; browser JS/DOM/GPU and allocator usable size are excluded".into(),"B includes standard GUI validation/lowering and normal visible refresh; B-A is not a pure query attribution".into(),"UI update completion is a CPU endpoint, not GPU presentation".into(),"All samples are retained, including maintenance overlap; inspect raw batch events".into()],
    }
    }
    pub(crate) fn finish(&mut self) {
        let capture_valid = |capture: &Value, ui: bool| {
            capture["dropped"].as_u64() == Some(0)
                && capture["capacity"].as_u64() == Some(4096)
                && capture["records"].is_array()
                && (!ui
                    || (capture["ui_observer"]["observer_dropped"].as_u64() == Some(0)
                        && capture["ui_observer"]["projection_pending"]
                            .as_array()
                            .is_some_and(Vec::is_empty)
                        && capture["ui_observer"]["update_pending"]
                            .as_array()
                            .is_some_and(Vec::is_empty)))
        };
        let ui = self.config.path == "B";
        let valid = self.samples.len() == self.config.samples
            && self.invalid_samples.is_empty()
            && self.batches.len() == self.config.samples / BATCH
            && self.batches.iter().all(|c| capture_valid(c, ui))
            && self
                .maintenance
                .iter()
                .filter_map(|event| event.get("capture"))
                .all(|c| capture_valid(c, false))
            && (!ui
                || (self.visible_proofs.len() == 2
                    && self.visible_proofs[0]["comparison_signature"]
                        == self.visible_proofs[1]["comparison_signature"]))
            && self.samples.iter().enumerate().all(|(index, s)| {
                s.index == index
                    && s.wall_ms.is_finite()
                    && s.wall_ms >= 0.
                    && s.allocation.accounting_complete
                    && diagnostic_snapshot_complete(&s.allocation)
                    && sample_stack_details_complete(s)
                    && s.root.is_some()
                    && s.to.session == s.from.session
                    && s.to.seq == s.from.seq + 1
                    && s.lifecycle_before.cursor == s.from
                    && s.lifecycle_after.cursor == s.to
                    && (!ui
                        || s.foreground_focus.as_ref().is_some_and(|focus| {
                            focus.at_dispatch
                                && focus.all_observed_pending_updates
                                && focus.at_endpoint_consumption
                                && focus.observed_pending_updates > 0
                        }))
            });
        let mut times: Vec<_> = if valid {
            self.samples.iter().map(|s| s.wall_ms).collect()
        } else {
            Vec::new()
        };
        times.sort_by(f64::total_cmp);
        self.quantiles = if times.is_empty() {
            Value::Null
        } else {
            let n = times.len();
            json!({"n":n,"method":"nearest_rank","p50_ms":times[(n+1)/2-1],"p95_ms":times[(95*n).div_ceil(100)-1],"max_ms":times[n-1]})
        };
        #[cfg(feature = "allocation-diagnostics")]
        if crate::allocation_diagnostics::stack_mode() {
            self.quantiles = Value::Null;
        }
        self.complete = valid;
    }
}

async fn maintain_a(
    session: &ProjectSessionHandle,
    recovery: &mut crate::session_recovery_host::SessionRecoveryHost,
    events: &mut Vec<Value>,
) -> Result<(), String> {
    let project = session.manifest().project_id;
    if let Some(error) = recovery.tick(Some(project)) {
        return Err(error);
    }
    if let Some((source, cursor)) = recovery.take_save_due(project, false) {
        let revision = source
            .current_project_revision()
            .map_err(|e| e.to_string())?;
        let started = Instant::now();
        let result = source
            .save_all_session_edits_with_history(
                SystemIdGenerator.generate(),
                "自动保存项目".into(),
                revision,
                cursor,
                ProjectSessionSaveHistory::Preserve,
            )
            .await
            .map_err(|e| e.to_string());
        match result {
            Ok(result) => {
                require_applied(&result.command)?;
                recovery.published(project, &source, result.saved_through);
                events.push(json!({"kind":"normal_autosave","cursor":cursor,"command":result.command.command_id,"wall_ms":started.elapsed().as_secs_f64()*1000.}));
            }
            Err(error) => {
                recovery.save_failed(project, cursor);
                return Err(error);
            }
        }
    }
    // Yield to the normal worker/IndexedDB recovery tasks; no timers or policy are disabled.
    if recovery.has_pending_io() {
        pause().await;
    }
    Ok(())
}

/// A: real product provider and adapter in a host with no UI construction.
pub async fn run_command(config: Config) -> Result<String, String> {
    #[cfg(feature = "allocation-diagnostics")]
    crate::allocation_diagnostics::configure_platform()?;
    config.validate()?;
    if config.path != "A" {
        return Err("Command runner requires path A".into());
    }
    let cold_start = Instant::now();
    let fixture = create_fixture(&config).await?;
    let provider = provider(&config).await?;
    let session = provider
        .open_project(fixture.locator.clone(), ProjectAccessMode::Writable)
        .await
        .map_err(|e| e.to_string())?;
    crate::session_api::configure_product_session(session.as_ref()).map_err(|e| e.to_string())?;
    let mut recovery = crate::session_recovery_host::SessionRecoveryHost::default();
    recovery.activate(&session);
    // Open the typed root via the authorized narrow API; retain no parallel author body.
    let cold_document = session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: fixture.project,
                asset: fixture.asset,
                expected_project_revision: session
                    .current_project_revision()
                    .map_err(|e| e.to_string())?,
                max_bytes: 8 * 1024 * 1024,
            },
            cell_storage::OperationContext::default(),
        )
        .await
        .map_err(|e| e.to_string())?;
    let mut author_revision = cold_document.document.revision;
    drop(cold_document);
    let mut report = Report::new(
        config.clone(),
        fixture,
        json!({"fixture_create_upgrade_reopen_ms":cold_start.elapsed().as_secs_f64()*1000.,"lifecycle":lifecycle(session.as_ref())?}),
    );
    let empty = AllocationWindow::start().map_err(|_| "empty allocation window busy")?;
    let empty_start = Instant::now();
    let empty_allocation = empty.finish().ok_or("empty allocation window replaced")?;
    report.cold["empty_allocator_window"] = json!({"wall_ms":empty_start.elapsed().as_secs_f64()*1000.,"allocation":empty_allocation,"subtracted":false});
    let mut capture = crate::authoring_diagnostics::start_capture(4096);
    let mut sequence = 0usize;
    let mut initial_warm_remaining = config.warmup;
    let mut after_save_warm = false;
    while report.samples.len() < config.samples {
        let measured = initial_warm_remaining == 0 && !after_save_warm;
        maintain_a(&session, &mut recovery, &mut report.maintenance).await?;
        let wait_started = Instant::now();
        while recovery.has_pending_io() {
            maintain_a(&session, &mut recovery, &mut report.maintenance).await?;
            pause().await;
            if wait_started.elapsed().as_secs() > 30 {
                return Err("original recovery work did not settle".into());
            }
        }
        let before = lifecycle(session.as_ref())?;
        let command = property_command(
            report.fixture.asset,
            report.fixture.target,
            author_revision,
            sequence,
        );
        let command_id = SystemIdGenerator.generate();
        let label = String::from("编辑 UI");
        let work_before = crate::authoring_diagnostics::numeric_work_snapshot()
            .ok_or("numeric observation missing")?;
        drop(capture.point(
            cell_project::diagnostics::ProjectPerformanceStage::UiCommandDispatch,
            Some(command_id),
        ));
        let window = start_window(if measured {
            Some(report.samples.len())
        } else {
            None
        })?;
        let started = Instant::now();
        let accepted = session
            .accept_session_edit_receipt(
                command_id,
                command,
                label,
                before.published_revision,
                before.cursor,
            )
            .await;
        let wall_ms = started.elapsed().as_secs_f64() * 1000.;
        let allocation = window.finish().ok_or("allocation window replaced")?;
        let work_after = crate::authoring_diagnostics::numeric_work_snapshot()
            .ok_or("numeric observation missing")?;
        drop(capture.point(
            cell_project::diagnostics::ProjectPerformanceStage::UiReceiptConsume,
            Some(command_id),
        ));
        #[cfg(feature = "allocation-diagnostics")]
        let stack_drain_timed_out = {
            let drain_started = Instant::now();
            while crate::allocation_diagnostics::stacks_pending()
                && drain_started.elapsed().as_secs() < 30
            {
                pause().await;
            }
            crate::allocation_diagnostics::stacks_pending()
        };
        #[cfg(feature = "allocation-diagnostics")]
        let mut stack_details = crate::allocation_diagnostics::details(&allocation);
        let accepted = match accepted {
            Ok(receipt) => receipt,
            Err(error) => {
                report.invalid_samples.push(json!({"sequence":sequence,"command_id":command_id,"before":before,"wall_ms":wall_ms,"allocation":allocation,"work_before":work_before,"work_after":work_after,"error":error.to_string()}));
                #[cfg(feature = "allocation-diagnostics")]
                if let Some(details) = stack_details.take() {
                    report
                        .invalid_samples
                        .push(json!({"drained_stack_details":details}));
                }
                crate::authoring_diagnostics::stop_capture(&capture);
                report
                    .batches
                    .push(crate::authoring_diagnostics::capture_snapshot_value()?);
                report.finish();
                return serde_json::to_string_pretty(&report).map_err(|e| e.to_string());
            }
        };
        // Consume a conclusive Accepted even if a sample is invalid; never replay the write.
        recovery.accepted_receipt(accepted.project, session.clone(), &accepted);
        #[cfg(feature = "allocation-diagnostics")]
        if stack_drain_timed_out {
            report.invalid_samples.push(json!({"sequence":sequence,"receipt":accepted,"allocation":allocation,"wall_ms":wall_ms,"work_before":work_before,"work_after":work_after,"stack_drain_watchdog_seconds":30,"callbacks_still_inflight":true,"partial_stack_details":stack_details.take(),"error":"stack drain timed out; no further diagnostic windows; retain original Session until normal publication/recovery ACK"}));
            crate::authoring_diagnostics::stop_capture(&capture);
            report
                .batches
                .push(crate::authoring_diagnostics::capture_snapshot_value()?);
            report.finish();
            let partial = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(path) = &config.output_path {
                std::fs::write(path, &partial).map_err(|e| e.to_string())?;
            }
            #[cfg(target_arch = "wasm32")]
            web_publish(&partial);
            // This is original-source lifecycle ownership, not another stack wait or
            // a replay of the edit. Publish an invalid diagnostic immediately, while
            // the ordinary host still retains the accepted author state and ACKs.
            let mut maintenance_error_recorded = false;
            loop {
                if let Err(error) =
                    maintain_a(&session, &mut recovery, &mut report.maintenance).await
                {
                    if !maintenance_error_recorded {
                        report.maintenance.push(json!({"kind":"post_watchdog_original_session_maintenance_error","error":error}));
                        maintenance_error_recorded = true;
                    }
                }
                if lifecycle(session.as_ref()).is_ok_and(|state| state.fully_published)
                    && !recovery.has_pending_io()
                {
                    break;
                }
                pause().await;
            }
            return serde_json::to_string_pretty(&report).map_err(|e| e.to_string());
        }
        let root = accepted
            .roots
            .iter()
            .find(|r| r.asset == report.fixture.asset);
        if accepted.status != ProjectSessionEditStatus::AcceptedInSession
            || accepted.from != before.cursor
            || accepted.to.session != before.cursor.session
            || accepted.to.seq != before.cursor.seq + 1
            || !allocation.accounting_complete
            || !wall_ms.is_finite()
            || root.is_none()
        {
            report.invalid_samples.push(json!({"sequence":sequence,"receipt":accepted,"wall_ms":wall_ms,"allocation":allocation,"work_before":work_before,"work_after":work_after,"error":"not an exact complete accepted +1 sample"}));
            #[cfg(feature = "allocation-diagnostics")]
            if let Some(details) = stack_details.take() {
                report
                    .invalid_samples
                    .push(json!({"drained_stack_details":details}));
            }
            crate::authoring_diagnostics::stop_capture(&capture);
            report
                .batches
                .push(crate::authoring_diagnostics::capture_snapshot_value()?);
            report.finish();
            return serde_json::to_string_pretty(&report).map_err(|e| e.to_string());
        }
        author_revision = root.unwrap().author_revision;
        let after = lifecycle(session.as_ref())?;
        if measured {
            report.samples.push(Sample {
                index: report.samples.len(),
                command_id,
                from: accepted.from,
                to: accepted.to,
                root: root.map(|r| r.root),
                wall_ms,
                allocation,
                work_before,
                work_after,
                history: accepted.history,
                lifecycle_before: before,
                lifecycle_after: after,
                foreground_focus: None,
                #[cfg(feature = "allocation-diagnostics")]
                stack_details: stack_details.take(),
            });
        } else if sequence == 0 || after_save_warm {
            report.maintenance.push(json!({"kind":if after_save_warm{"first_command_after_save_excluded_from_warm_samples"}else{"cold_first_command_excluded_from_warm_samples"},"sequence":sequence,"command_id":command_id,"from":accepted.from,"to":accepted.to,"wall_ms":wall_ms,"allocation":allocation,"work_before":work_before,"work_after":work_after}));
        }
        sequence += 1;
        let finished_after_save_warm = after_save_warm;
        if initial_warm_remaining > 0 {
            initial_warm_remaining -= 1;
        }
        after_save_warm = false;
        let barrier = (initial_warm_remaining == 0 && sequence == config.warmup)
            || (measured && report.samples.len() % BATCH == 0);
        if barrier || finished_after_save_warm {
            while recovery.has_pending_io() {
                maintain_a(&session, &mut recovery, &mut report.maintenance).await?;
                pause().await;
            }
            crate::authoring_diagnostics::stop_capture(&capture);
            let snapshot = crate::authoring_diagnostics::capture_snapshot_value()?;
            if snapshot["dropped"].as_u64() != Some(0) {
                report
                    .invalid_samples
                    .push(json!({"error":"Core capture dropped records"}));
            }
            if measured {
                report.batches.push(snapshot);
            } else {
                report
                    .maintenance
                    .push(json!({"kind":"warmup_capture","capture":snapshot}));
            }
            if barrier {
                let maintenance_capture = crate::authoring_diagnostics::start_capture(4096);
                let barrier_start = Instant::now();
                let history = session.history_state().map_err(|e| e.to_string())?;
                loop {
                    maintain_a(&session, &mut recovery, &mut report.maintenance).await?;
                    if let Ok(state) = lifecycle(session.as_ref()) {
                        if state.fully_published && !recovery.has_pending_io() {
                            if history != session.history_state().map_err(|e| e.to_string())? {
                                return Err("normal Preserve autosave changed history".into());
                            }
                            crate::authoring_diagnostics::stop_capture(&maintenance_capture);
                            let snapshot = crate::authoring_diagnostics::capture_snapshot_value()?;
                            if snapshot["dropped"].as_u64() != Some(0) {
                                report
                                    .invalid_samples
                                    .push(json!({"error":"maintenance capture dropped records"}));
                            }
                            report.maintenance.push(json!({"kind":"normal_product_idle_autosave_recovery_ack","wall_ms":barrier_start.elapsed().as_secs_f64()*1000.,"lifecycle":state,"history":history,"capture":snapshot}));
                            break;
                        }
                    }
                    if barrier_start.elapsed().as_secs() > 75 {
                        return Err("normal autosave/recovery barrier timed out".into());
                    }
                    pause().await;
                }
                after_save_warm = report.samples.len() < config.samples;
            }
            if report.samples.len() < config.samples {
                capture = crate::authoring_diagnostics::start_capture(4096);
            }
        }
    }
    report.finish();
    serde_json::to_string_pretty(&report).map_err(|e| e.to_string())
}

#[cfg(not(target_arch = "wasm32"))]
pub fn run_native(path: &std::path::Path) -> Result<(), String> {
    if std::fs::metadata(path).map_err(|e| e.to_string())?.len() > 64 * 1024 {
        return Err("config byte budget".into());
    }
    let config: Config = serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let output = config.output_path.clone().ok_or("output path missing")?;
    let report = pollster::block_on(run_command(config))?;
    std::fs::write(output, report).map_err(|e| e.to_string())
}

pub(crate) async fn pause() {
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::sleep(std::time::Duration::from_millis(1));
    #[cfg(target_arch = "wasm32")]
    {
        let _ = wasm_bindgen_futures::JsFuture::from(web_delay()).await;
    }
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(inline_js = r#"
export function cellReadScaleDelay(){return new Promise(r=>setTimeout(r,1));}
export function cellReadScalePublish(text){globalThis.__cellReadScaleReport=text; console.log('CELL_READ_SCALE_REPORT='+text);}
export async function cellReadScaleFetchConfig(url){
 if(url.length>4096)throw new Error('config URL budget');
 const target=new URL(url,location.href);if(target.origin!==location.origin)throw new Error('same-origin config required');
 const response=await fetch(target,{cache:'no-store',redirect:'error'});if(!response.ok)throw new Error('config HTTP '+response.status);
 if(Number(response.headers.get('content-length'))>65536)throw new Error('config byte budget');
 const reader=response.body.getReader();const chunks=[];let size=0;
 for(;;){const item=await reader.read();if(item.done)break;size+=item.value.byteLength;if(size>65536||chunks.length>=4096){await reader.cancel();throw new Error('config byte/chunk budget');}chunks.push(item.value);}
 const bytes=new Uint8Array(size);let offset=0;for(const chunk of chunks){bytes.set(chunk,offset);offset+=chunk.length;}
 return new TextDecoder('utf-8',{fatal:true}).decode(bytes);
}
"#)]
extern "C" {
    #[wasm_bindgen::prelude::wasm_bindgen(js_name=cellReadScaleDelay)]
    fn web_delay() -> js_sys::Promise;
    #[wasm_bindgen::prelude::wasm_bindgen(js_name=cellReadScalePublish)]
    pub(crate) fn web_publish(text: &str);
    #[wasm_bindgen::prelude::wasm_bindgen(catch,js_name=cellReadScaleFetchConfig)]
    async fn web_fetch_config(url: &str) -> Result<wasm_bindgen::JsValue, wasm_bindgen::JsValue>;
}
#[cfg(target_arch = "wasm32")]
pub(crate) async fn fetch_config(url: &str) -> Result<Config, String> {
    if url.len() > 4096 {
        return Err("config URL budget".into());
    }
    let text = web_fetch_config(url)
        .await
        .map_err(|e| format!("bounded config fetch {e:?}"))?
        .as_string()
        .ok_or("config text absent")?;
    let config: Config = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    config.validate()?;
    Ok(config)
}
#[cfg(target_arch = "wasm32")]
pub fn start_web_command_only() -> Result<bool, wasm_bindgen::JsValue> {
    let query = web_sys::UrlSearchParams::new_with_str(
        &web_sys::window()
            .ok_or_else(|| wasm_bindgen::JsValue::from_str("window missing"))?
            .location()
            .search()?,
    )?;
    if query.get_all("read_scale_command").length() > 1
        || query.get_all("read_scale_gui").length() > 1
        || (query.has("read_scale_command") && query.has("read_scale_gui"))
    {
        return Err(wasm_bindgen::JsValue::from_str(
            "one benchmark mode/config URL per page",
        ));
    }
    let Some(url) = query.get("read_scale_command") else {
        return Ok(false);
    };
    wasm_bindgen_futures::spawn_local(async move {
        let result = async { run_command(fetch_config(&url).await?).await }.await;
        match result{Ok(report)=>web_publish(&report),Err(error)=>web_publish(&json!({"schema_id":REPORT_SCHEMA,"schema_version":1,"complete":false,"error":error}).to_string())}
    });
    Ok(true)
}

/// Keep the default R3 window and wire unchanged when runtime diagnostics are absent.
pub(crate) fn start_window(formal_index: Option<usize>) -> Result<AllocationWindow, String> {
    #[cfg(feature = "allocation-diagnostics")]
    {
        return crate::allocation_diagnostics::start_window(formal_index);
    }
    #[cfg(not(feature = "allocation-diagnostics"))]
    {
        let _ = formal_index;
        AllocationWindow::start().map_err(|_| "allocation window busy".into())
    }
}
pub(crate) fn diagnostic_snapshot_complete(snapshot: &AllocationSnapshot) -> bool {
    #[cfg(feature = "allocation-diagnostics")]
    {
        snapshot.diagnostics.as_ref().is_none_or(|diagnostics| {
            diagnostics.complete
                && diagnostics
                    .stack
                    .as_ref()
                    .is_none_or(|stack| stack.detail_complete)
        })
    }
    #[cfg(not(feature = "allocation-diagnostics"))]
    {
        let _ = snapshot;
        true
    }
}

fn sample_stack_details_complete(sample: &Sample) -> bool {
    #[cfg(feature = "allocation-diagnostics")]
    {
        let selected = sample
            .allocation
            .diagnostics
            .as_ref()
            .is_some_and(|diagnostics| diagnostics.stack.is_some());
        if selected {
            sample
                .stack_details
                .as_ref()
                .is_some_and(|details| details.complete())
        } else {
            sample.stack_details.is_none()
        }
    }
    #[cfg(not(feature = "allocation-diagnostics"))]
    {
        let _ = sample;
        true
    }
}
