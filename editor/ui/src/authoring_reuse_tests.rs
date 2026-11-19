//! Same exact formal UI project, two cold opens, only the adapter proof opt-in differs.
use super::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_storage::*;
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};

fn provider(root: &Path) -> ProjectStoreProviderHandle {
    let p: ProjectStoreProviderHandle = Arc::new(
        DesktopProjectStoreProvider::with_user_state_root(root.join("user-state")),
    );
    p.register_domain_adapters(vec![Arc::new(crate::UiProjectAdapter::new())])
        .unwrap();
    p
}
fn directory() -> PathBuf {
    let base = std::env::var_os("CELL_UI_COMMAND_QA_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            if cfg!(target_os = "macos") {
                PathBuf::from("/Volumes/App/codex/cell-parabola-initial-20261106/ui-formal-tests")
            } else {
                std::env::temp_dir().join("cell-ui-command-authoring")
            }
        });
    std::fs::create_dir_all(&base).unwrap();
    let path = base.join(format!(
        "reuse-{}",
        SystemIdGenerator.generate::<ProjectCommandId>()
    ));
    std::fs::create_dir(&path).unwrap();
    path
}
async fn execute(s: &ProjectSessionHandle, c: ProjectCommand) {
    let r = s
        .accept_session_edit(
            SystemIdGenerator.generate(),
            c,
            "Current UI transition verification".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        r.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        r.diagnostics
    );
}
async fn author(
    s: &ProjectSessionHandle,
    asset: AssetId,
) -> (ProjectAuthorDocument, LayoutDocument) {
    let a = s
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: s.manifest().project_id,
                asset,
                expected_project_revision: s.current_project_revision().unwrap(),
                max_bytes: 8 << 20,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    let d = crate::UiProjectAdapter::new()
        .decode_layout(a.document.bytes.materialize(8 << 20).unwrap())
        .unwrap();
    (a, d)
}
async fn action(
    s: &ProjectSessionHandle,
    asset: AssetId,
    target: cell_semantics::SemanticRef,
    operation: &str,
    args: Vec<(&str, SemanticValue)>,
) {
    let (a, _) = author(s, asset).await;
    execute(
        s,
        ProjectCommand::ApplySemanticAction {
            asset,
            request: cell_semantics::SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target,
                operation: operation.parse().unwrap(),
                arguments: args
                    .into_iter()
                    .map(|(k, v)| (k.parse().unwrap(), v))
                    .collect(),
                expected_revision: Some(a.document.revision),
                dry_run: false,
            },
        },
    )
    .await;
}
async fn save_current(s: &ProjectSessionHandle) {
    let plan = s
        .prepare_session_save_scoped_with_history(
            SystemIdGenerator.generate(),
            ProjectSessionSaveScope::Project,
            ProjectSessionSaveHistory::Preserve,
            "Save frozen current UI".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        s.apply_prepared_session_save(plan)
            .await
            .unwrap()
            .command
            .status,
        ProjectCommandStatus::Applied
    );
}
async fn fixture(run: &Path, staged_saves: bool) -> (AssetId, Vec<u8>, VirtualPath) {
    let root = run.join("Current.cell");
    let p = provider(run);
    let s = ProjectLifecycleCommands::trusted_local(p.as_ref())
        .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: "Local UI authoring".into(),
            locator: Some(ProjectLocator::DesktopPath(root.clone())),
        }))
        .await
        .into_session()
        .unwrap();
    execute(
        &s,
        ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project {
                id: s.manifest().project_id,
            },
            name: "Main.ui".into(),
            kind: db::AssetKind::Custom("ui".into()),
        },
    )
    .await;
    let asset = *s.current_catalog().unwrap().assets.keys().next().unwrap();
    let (_, d) = author(&s, asset).await;
    action(
        &s,
        asset,
        crate::widget_ref(asset, d.root),
        "ui.widget_create",
        vec![
            ("ui.widget_kind", SemanticValue::Text("Label".into())),
            ("ui.name", SemanticValue::Text("Status".into())),
        ],
    )
    .await;
    if staged_saves {
        save_current(&s).await;
    }
    action(
        &s,
        asset,
        blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
        "behavior.ensure",
        vec![],
    )
    .await;
    let (_, d) = author(&s, asset).await;
    let def = d.attachment.as_ref().unwrap().inline_definition().unwrap();
    action(
        &s,
        asset,
        blueprint_editor::behavior::definition_ref(asset.into_raw(), def.id),
        "behavior.variable_create",
        vec![
            ("behavior.name", SemanticValue::Text("parameter".into())),
            (
                "behavior.type",
                blueprint_editor::public_interface::pin_type_semantic(
                    blueprint_definition::PinType::Number,
                ),
            ),
            (
                "behavior.value",
                blueprint_editor::behavior::author_value_semantic(
                    &blueprint_definition::AuthorValue::Number(1.0),
                ),
            ),
        ],
    )
    .await;
    if staged_saves {
        save_current(&s).await;
    }
    let (_, d) = author(&s, asset).await;
    let label = d.nodes.values().find(|n| n.tag == "Label").unwrap().id;
    action(
        &s,
        asset,
        crate::widget_ref(asset, label),
        "ui.property_set",
        vec![
            ("ui.property_name", SemanticValue::Text("text".into())),
            ("ui.property_value", SemanticValue::Text("ready".into())),
        ],
    )
    .await;
    let plan = s
        .prepare_session_save_scoped_with_history(
            SystemIdGenerator.generate(),
            ProjectSessionSaveScope::Project,
            ProjectSessionSaveHistory::Preserve,
            "Saved exact UI".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        s.apply_prepared_session_save(plan)
            .await
            .unwrap()
            .command
            .status,
        ProjectCommandStatus::Applied
    );
    let (a, _) = author(&s, asset).await;
    let expected = a.document.bytes.materialize(8 << 20).unwrap().to_vec();
    std::fs::write(run.join("expected-metadata.json"),serde_json::to_vec(&serde_json::json!({"history":s.history_state().unwrap(),"revision":s.current_project_revision().unwrap(),"cursor":s.edit_cursor().unwrap(),"catalog":s.current_catalog().unwrap()})).unwrap()).unwrap();
    drop(s);
    drop(p);
    let storage = DesktopFsStorage::builder()
        .mount_read_only(StorageScheme::Project, &root)
        .build()
        .unwrap();
    let mut candidates = Vec::new();
    for prefix in std::fs::read_dir(root.join(".cell/objects")).unwrap() {
        for entry in std::fs::read_dir(prefix.unwrap().path()).unwrap() {
            let path = entry.unwrap().path();
            if !path.is_file() {
                continue;
            }
            let relative = path
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let virtual_path = VirtualPath::new(StorageScheme::Project, relative).unwrap();
            let bytes =
                Storage::read(&storage, &virtual_path, &OperationContext::default()).unwrap();
            let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                continue;
            };
            if value.get("role").and_then(Value::as_str) == Some("delta")
                && bytes
                    .windows(UI_AUTHORING_EFFECT_SCHEMA.len())
                    .any(|b| b == UI_AUTHORING_EFFECT_SCHEMA.as_bytes())
            {
                candidates.push(virtual_path);
            }
        }
    }
    assert!(
        !candidates.is_empty(),
        "formal authoring delta objects must exist"
    );
    candidates.sort_by(|a, b| a.path().cmp(b.path()));
    (asset, expected, candidates.remove(0))
}
#[derive(Clone)]
struct FaultFs {
    inner: Arc<DesktopFsStorage>,
    target: VirtualPath,
    nth: usize,
    reads: Arc<AtomicUsize>,
    fired: Arc<AtomicBool>,
    narrow_profile: Option<Arc<AtomicU64>>,
}
impl Storage for FaultFs {
    fn capabilities(&self, s: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        self.inner.capabilities(s)
    }
    fn read(&self, p: &VirtualPath, c: &OperationContext) -> Result<Vec<u8>, StorageError> {
        let mut bytes = self.inner.read(p, c)?;
        if p == &self.target && self.reads.fetch_add(1, Ordering::SeqCst) + 1 == self.nth {
            assert!(!bytes.is_empty());
            if let Some(limit) = &self.narrow_profile {
                limit.store(1, Ordering::SeqCst);
            } else {
                bytes[0] ^= 1;
            }
            self.fired.store(true, Ordering::SeqCst);
        }
        Ok(bytes)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: ByteRange,
        c: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.inner.read_range(p, r, c)
    }
    fn write_atomic(
        &self,
        p: &VirtualPath,
        b: &[u8],
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.write_atomic(p, b, c)
    }
    fn apply_batch_atomic(
        &self,
        m: &[StorageMutation],
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.apply_batch_atomic(m, c)
    }
    fn metadata(&self, p: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        self.inner.metadata(p)
    }
    fn list(&self, p: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
        self.inner.list(p)
    }
    fn copy(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.copy(a, b, c)
    }
    fn move_path(
        &self,
        a: &VirtualPath,
        b: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.move_path(a, b, c)
    }
    fn remove(&self, p: &VirtualPath) -> Result<(), StorageError> {
        self.inner.remove(p)
    }
    fn flush(&self, s: StorageScheme) -> Result<(), StorageError> {
        self.inner.flush(s)
    }
    fn flush_parent(&self, p: &VirtualPath) -> Result<(), StorageError> {
        self.inner.flush_parent(p)
    }
}
async fn cold(
    run: &Path,
    asset: AssetId,
    expected: &[u8],
    target: &VirtualPath,
    reuse: bool,
    frozen: bool,
    nth: usize,
) -> (bool, UiAuthorWorkStats, usize, bool) {
    cold_with_profile(run, asset, expected, target, reuse, frozen, nth, None).await
}
async fn cold_with_profile(
    run: &Path,
    asset: AssetId,
    expected: &[u8],
    target: &VirtualPath,
    reuse: bool,
    frozen: bool,
    nth: usize,
    profile: Option<Arc<AtomicU64>>,
) -> (bool, UiAuthorWorkStats, usize, bool) {
    cold_flags(
        run, asset, expected, target, reuse, frozen, false, nth, profile,
    )
    .await
}
async fn cold_flags(
    run: &Path,
    asset: AssetId,
    expected: &[u8],
    target: &VirtualPath,
    reuse: bool,
    frozen: bool,
    checkpoint: bool,
    nth: usize,
    profile: Option<Arc<AtomicU64>>,
) -> (bool, UiAuthorWorkStats, usize, bool) {
    cold_all_flags(
        run, asset, expected, target, reuse, frozen, checkpoint, false, nth, profile,
    )
    .await
}
async fn cold_all_flags(
    run: &Path,
    asset: AssetId,
    expected: &[u8],
    target: &VirtualPath,
    reuse: bool,
    frozen: bool,
    checkpoint: bool,
    saved_image: bool,
    nth: usize,
    profile: Option<Arc<AtomicU64>>,
) -> (bool, UiAuthorWorkStats, usize, bool) {
    let fs = FaultFs {
        inner: Arc::new(
            DesktopFsStorage::builder()
                .mount_read_only(StorageScheme::Project, run.join("Current.cell"))
                .build()
                .unwrap(),
        ),
        target: target.clone(),
        nth,
        reads: Arc::new(AtomicUsize::new(0)),
        fired: Arc::new(AtomicBool::new(false)),
        narrow_profile: profile.clone(),
    };
    let counter = fs.reads.clone();
    let fired = fs.fired.clone();
    let mut adapter = crate::UiProjectAdapter::new()
        .with_transition_reuse_for_test(reuse)
        .with_frozen_save_reuse_for_test(frozen)
        .with_checkpoint_save_reuse_for_test(checkpoint)
        .with_saved_image_reuse_for_test(saved_image);
    if let Some(limit) = profile {
        adapter = adapter.with_body_limit_for_test(limit);
    }
    let adapter: Arc<dyn ProjectDomainAdapter> = Arc::new(adapter);
    reset_author_work_stats();
    let loaded = ProjectResourceSession::open_with_domains(
        fs,
        ProjectAccessMode::ReadOnly,
        SystemIdGenerator,
        db::HistoryLimits::default(),
        vec![adapter],
        None,
    )
    .await;
    let stats = author_work_stats();
    stop_author_work_stats();
    if let Ok(session) = &loaded {
        let actual = serde_json::json!({"history":session.history_state(),"revision":session.revision(),"cursor":session.edit_cursor(),"catalog":session.state().catalog});
        let saved: Value =
            serde_json::from_slice(&std::fs::read(run.join("expected-metadata.json")).unwrap())
                .unwrap();
        assert_eq!(
            actual, saved,
            "complete catalog, cursor, revision and Preserve history stay bound to the same saved project"
        );
        let foreign = cell_permission::PrincipalContext::new(SystemIdGenerator.generate());
        let denied = session
            .read_author_document(
                &foreign,
                &ProjectAuthorDocumentRequest {
                    project: session.state().catalog.project_id,
                    asset,
                    expected_project_revision: session.revision(),
                    max_bytes: 8 << 20,
                },
                &OperationContext::default(),
            )
            .await;
        assert!(
            matches!(denied,Err(ref e) if e.code()==ProjectSessionErrorCode::PermissionDenied),
            "derived roots never authorize a foreign principal"
        );
        assert_eq!(
            session.state().working_copies[&asset]
                .bytes
                .materialize(8 << 20)
                .unwrap(),
            expected
        );
    }
    (
        loaded.is_ok(),
        stats,
        counter.load(Ordering::SeqCst),
        fired.load(Ordering::SeqCst),
    )
}

#[test]
fn born_unsaved_local_properties_use_one_real_typed_prepare_per_command() {
    pollster::block_on(async {
        let run = directory();
        let p = provider(&run);
        let s = ProjectLifecycleCommands::trusted_local(p.as_ref())
            .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
                name: "Local property provenance".into(),
                locator: Some(ProjectLocator::DesktopPath(run.join("Local.cell"))),
            }))
            .await
            .into_session()
            .unwrap();
        execute(
            &s,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: s.manifest().project_id,
                },
                name: "Main.ui".into(),
                kind: db::AssetKind::Custom("ui".into()),
            },
        )
        .await;
        let asset = *s.current_catalog().unwrap().assets.keys().next().unwrap();
        let (_, d) = author(&s, asset).await;
        let target = crate::widget_ref(asset, d.root);
        let before = s.edit_cursor().unwrap();
        let history = s.history_state().unwrap();
        let published = s.current_project_revision().unwrap();
        reset_author_work_stats();
        for index in 0..32 {
            action(
                &s,
                asset,
                target.clone(),
                "ui.properties_set",
                vec![(
                    "ui.edits",
                    SemanticValue::List(vec![SemanticValue::Object(BTreeMap::from([
                        (
                            "ui.node".parse().unwrap(),
                            SemanticValue::Reference(Box::new(target.clone())),
                        ),
                        (
                            "ui.property_name".parse().unwrap(),
                            SemanticValue::Text("text".into()),
                        ),
                        (
                            "ui.property_value".parse().unwrap(),
                            SemanticValue::Text(format!("value {index}")),
                        ),
                    ]))]),
                )],
            )
            .await;
        }
        let work = author_work_stats();
        stop_author_work_stats();
        assert_eq!(work.property_prepares, 32, "{work:?}");
        assert_eq!(work.authoring_prepares, 0);
        assert_eq!(s.edit_cursor().unwrap().seq, before.seq + 32);
        assert_eq!(s.history_state().unwrap().undo_len, history.undo_len + 32);
        assert_eq!(
            s.current_project_revision().unwrap(),
            published,
            "no Save or history clearing creates the provenance proof"
        );
        println!("UI_UNSAVED_LOCAL_PROVENANCE commands=32 work={work:?}");
        let (_, d) = author(&s, asset).await;
        assert_eq!(d.nodes[&d.root].text, "value 31");
    });
}
#[test]
fn ui_local_record_reuse_reduces_duplicate_derivations_and_still_rereads_corrupt_delta() {
    pollster::block_on(async {
        let run = directory();
        let (asset, expected, target) = fixture(&run, false).await;
        let (a, without, _, _) =
            cold(&run, asset, &expected, &target, false, false, usize::MAX).await;
        let (b, with, reads, _) =
            cold(&run, asset, &expected, &target, true, false, usize::MAX).await;
        assert!(a && b);
        println!("UI_LOCAL_REUSE without={without:?} with={with:?} fresh_reads={reads}");
        assert!(with.authoring_transitions < without.authoring_transitions);
        assert!(with.authoring_persisted_decodes < without.authoring_persisted_decodes);
        assert!(without.authoring_prepares > 0);
        assert_eq!(with.authoring_prepares, 0);
        assert!(reads >= 2, "reused deltas remain freshly read");
        let (ok, work, _, fired) = cold(&run, asset, &expected, &target, true, false, reads).await;
        assert!(!ok && fired);
        assert!(
            work.authoring_transitions > 0,
            "fault occurs after an actual initial derivation, never bypassing the original hash read"
        );
    });
}

#[test]
fn ui_frozen_save_reuse_keeps_preserve_history_and_final_fresh_raw_validation() {
    pollster::block_on(async {
        let run = directory();
        let (asset, expected, _) = fixture(&run, true).await;
        let hash = db::BlobId::for_bytes(&expected).hex();
        let target = VirtualPath::new(
            StorageScheme::Project,
            format!(".cell/objects/{}/{hash}", &hash[..2]),
        )
        .unwrap();
        let (a, without, _, _) =
            cold(&run, asset, &expected, &target, true, false, usize::MAX).await;
        let (b, with, reads, _) =
            cold(&run, asset, &expected, &target, true, true, usize::MAX).await;
        println!(
            "UI_FROZEN_SAVE_REUSE baseline_open={a} optimized_open={b} without={without:?} with={with:?} final_raw_reads={reads}"
        );
        assert!(a && b);
        assert!(
            with.authoring_prepares < without.authoring_prepares
                || with.authoring_transitions < without.authoring_transitions
                || with.full_decodes < without.full_decodes
        );
        assert!(reads >= 1);
        let storage = DesktopFsStorage::builder()
            .mount_read_only(StorageScheme::Project, run.join("Current.cell"))
            .build()
            .unwrap();
        let read_ref = |reference: &Value| -> Value {
            let hash = reference["digest"]
                .as_str()
                .unwrap()
                .strip_prefix("blob:")
                .unwrap();
            let path = VirtualPath::new(
                StorageScheme::Project,
                format!(".cell/objects/{}/{hash}", &hash[..2]),
            )
            .unwrap();
            serde_json::from_slice(&storage.read(&path, &OperationContext::default()).unwrap())
                .unwrap()
        };
        let head: Value = serde_json::from_slice(
            &std::fs::read(run.join("Current.cell/.cell/HEAD.json")).unwrap(),
        )
        .unwrap();
        let checkpoint = read_ref(&head["root_view"]["checkpoint"]);
        let frame = read_ref(&checkpoint["payload"]["save_proof"]);
        let frozen = &frame["payload"]["save"]["frozen_state"];
        let hash = frozen["digest"]
            .as_str()
            .unwrap()
            .strip_prefix("blob:")
            .unwrap();
        let frozen_target = VirtualPath::new(
            StorageScheme::Project,
            format!(".cell/objects/{}/{hash}", &hash[..2]),
        )
        .unwrap();
        let limit = Arc::new(AtomicU64::new(8 << 20));
        let (profile_ok, profile_work, _, profile_fired) = cold_with_profile(
            &run,
            asset,
            &expected,
            &frozen_target,
            true,
            true,
            1,
            Some(limit),
        )
        .await;
        println!(
            "UI_FROZEN_PROFILE result={profile_ok} fired={profile_fired} completed_prepares={}",
            profile_work.authoring_prepares
        );
        assert!(
            !profile_ok && profile_fired,
            "narrowing current body profile during original frozen N state read rejects borrowed roots"
        );
        // Record a separate final-physical-Raw timing boundary; it lies after
        // this frozen-N reuse contract. The final fresh hash test below still
        // applies at that exact last read.
        let baseline_limit = Arc::new(AtomicU64::new(8 << 20));
        let (_, _, baseline_reads, _) =
            cold(&run, asset, &expected, &target, true, false, usize::MAX).await;
        let (baseline_late, _, _, baseline_fired) = cold_with_profile(
            &run,
            asset,
            &expected,
            &target,
            true,
            false,
            baseline_reads,
            Some(baseline_limit),
        )
        .await;
        println!("UI_LATE_PROFILE_WITHOUT_FROZEN result={baseline_late} fired={baseline_fired}");
        let (ok, work, _, fired) = cold(&run, asset, &expected, &target, true, true, reads).await;
        assert!(!ok && fired);
        assert!(
            work.authoring_prepares > 0 || work.authoring_transitions > 0,
            "initial material proof was actually checked before the last Raw read"
        );
    });
}

#[test]
#[ignore = "explicit existing project path; readonly diagnostic of generic immutable UI contract"]
fn ui_readonly_frozen_save_probe() {
    let root = PathBuf::from(
        std::env::var_os("CELL_UI_FROZEN_REUSE_PROBE")
            .expect("explicit readonly project path required"),
    );
    let enabled = std::env::var("CELL_UI_FROZEN_REUSE_ENABLED").as_deref() == Ok("1");
    let checkpoint = std::env::var("CELL_UI_CHECKPOINT_REUSE_ENABLED").as_deref() == Ok("1");
    let saved_override = std::env::var("CELL_UI_SAVED_IMAGE_REUSE_ENABLED")
        .ok()
        .map(|value| value == "1");
    pollster::block_on(async {
        let fs = DesktopFsStorage::builder()
            .mount_read_only(StorageScheme::Project, &root)
            .build()
            .unwrap();
        reset_author_work_stats();
        let mut adapter = crate::UiProjectAdapter::new()
            .with_frozen_save_reuse_for_test(enabled)
            .with_checkpoint_save_reuse_for_test(checkpoint);
        if let Some(reuse) = saved_override {
            adapter = adapter.with_saved_image_reuse_for_test(reuse);
        }
        let saved_image = adapter.supports_same_job_saved_image_reuse();
        let result = ProjectResourceSession::open_with_domains(
            fs,
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(adapter)],
            None,
        )
        .await;
        let stats = author_work_stats();
        stop_author_work_stats();
        match result {
            Ok(session) => {
                let ui = session
                    .state()
                    .working_copies
                    .iter()
                    .find(|(_, d)| d.domain == "cell.ui")
                    .expect("current UI author");
                let bytes = ui.1.bytes.materialize(8 << 20).unwrap();
                if let Some(path) = std::env::var_os("CELL_UI_FROZEN_REUSE_EXPECTED") {
                    assert_eq!(bytes, std::fs::read(path).unwrap());
                }
                println!(
                    "UI_FROZEN_PROBE enabled={enabled} checkpoint={checkpoint} saved_image={saved_image} open=true bytes={} stats={stats:?}",
                    bytes.len()
                );
            }
            Err(error) => println!(
                "UI_FROZEN_PROBE enabled={enabled} checkpoint={checkpoint} saved_image={saved_image} open=false error={error:?} stats={stats:?}"
            ),
        }
    });
}

#[test]
fn ui_checkpoint_preserve_save_fallback_keeps_metadata_permission_and_fresh_material_checks() {
    pollster::block_on(async {
        let run = directory();
        let (asset, expected, _) = fixture(&run, true).await;
        let hash = db::BlobId::for_bytes(&expected).hex();
        let raw = VirtualPath::new(
            StorageScheme::Project,
            format!(".cell/objects/{}/{hash}", &hash[..2]),
        )
        .unwrap();
        let (without_ok, without, _, _) = cold_flags(
            &run,
            asset,
            &expected,
            &raw,
            true,
            false,
            false,
            usize::MAX,
            None,
        )
        .await;
        let (with_ok, with, reads, _) = cold_flags(
            &run,
            asset,
            &expected,
            &raw,
            true,
            false,
            true,
            usize::MAX,
            None,
        )
        .await;
        println!(
            "UI_CHECKPOINT_REUSE without_ok={without_ok} with_ok={with_ok} without={without:?} with={with:?} raw_reads={reads}"
        );
        assert!(without_ok && with_ok);
        // A project stopped directly at Save has no later checkpoint coverage.
        // The checkpoint-proof contract must retain the ordinary path here;
        // its positive maintenance-seam case is covered by Project Core.
        assert_eq!(with, without);
        let (corrupt_ok, work, _, fired) =
            cold_flags(&run, asset, &expected, &raw, true, false, true, reads, None).await;
        assert!(!corrupt_ok && fired);
        assert!(work.authoring_prepares > 0 || work.authoring_transitions > 0);
        let root = run.join("Current.cell");
        let storage = DesktopFsStorage::builder()
            .mount_read_only(StorageScheme::Project, &root)
            .build()
            .unwrap();
        let head: Value =
            serde_json::from_slice(&std::fs::read(root.join(".cell/HEAD.json")).unwrap()).unwrap();
        let cp = &head["root_view"]["checkpoint"];
        let hash = cp["digest"]
            .as_str()
            .unwrap()
            .strip_prefix("blob:")
            .unwrap();
        let cp_path = VirtualPath::new(
            StorageScheme::Project,
            format!(".cell/objects/{}/{hash}", &hash[..2]),
        )
        .unwrap();
        let cp: Value = serde_json::from_slice(
            &storage
                .read(&cp_path, &OperationContext::default())
                .unwrap(),
        )
        .unwrap();
        let state = &cp["payload"]["state"];
        let hash = state["digest"]
            .as_str()
            .unwrap()
            .strip_prefix("blob:")
            .unwrap();
        let state_path = VirtualPath::new(
            StorageScheme::Project,
            format!(".cell/objects/{}/{hash}", &hash[..2]),
        )
        .unwrap();
        let limit = Arc::new(AtomicU64::new(8 << 20));
        let (narrow_ok, narrow_work, _, narrow_fired) = cold_flags(
            &run,
            asset,
            &expected,
            &state_path,
            true,
            false,
            true,
            2,
            Some(limit),
        )
        .await;
        println!(
            "UI_CHECKPOINT_PROFILE result={narrow_ok} fired={narrow_fired} prepares={}",
            narrow_work.authoring_prepares
        );
        assert!(!narrow_ok && narrow_fired);
    });
}

#[test]
fn ui_saved_image_reuse_keeps_complete_state_and_final_fresh_raw_validation() {
    pollster::block_on(async {
        let adapter = crate::UiProjectAdapter::new();
        assert!(adapter.supports_same_job_saved_image_reuse());
        assert!(!adapter.supports_same_job_frozen_save_reuse());
        assert!(!adapter.supports_same_job_checkpoint_save_reuse());
        let run = directory();
        let (asset, expected, _) = fixture(&run, true).await;
        let hash = db::BlobId::for_bytes(&expected).hex();
        let raw = VirtualPath::new(
            StorageScheme::Project,
            format!(".cell/objects/{}/{hash}", &hash[..2]),
        )
        .unwrap();
        let (off_ok, off, _, _) = cold_all_flags(
            &run,
            asset,
            &expected,
            &raw,
            true,
            false,
            false,
            false,
            usize::MAX,
            None,
        )
        .await;
        let (on_ok, on, reads, _) = cold_all_flags(
            &run,
            asset,
            &expected,
            &raw,
            true,
            false,
            false,
            true,
            usize::MAX,
            None,
        )
        .await;
        println!(
            "UI_SAVED_IMAGE_REUSE baseline_open={off_ok} optimized_open={on_ok} without={off:?} with={on:?} final_raw_reads={reads}"
        );
        assert!(off_ok && on_ok);
        assert!(
            on.full_decodes < off.full_decodes
                || on.authoring_transitions < off.authoring_transitions
        );
        let (corrupt_ok, corrupt_work, _, corrupt_fired) = cold_all_flags(
            &run, asset, &expected, &raw, true, false, false, true, reads, None,
        )
        .await;
        assert!(!corrupt_ok && corrupt_fired);
        assert!(corrupt_work.authoring_prepares > 0 || corrupt_work.authoring_transitions > 0);

        let root = run.join("Current.cell");
        let head: Value =
            serde_json::from_slice(&std::fs::read(root.join(".cell/HEAD.json")).unwrap()).unwrap();
        let read_ref = |reference: &Value| -> Value {
            let hash = reference["digest"]
                .as_str()
                .unwrap()
                .strip_prefix("blob:")
                .unwrap();
            serde_json::from_slice(
                &std::fs::read(root.join(format!(".cell/objects/{}/{hash}", &hash[..2]))).unwrap(),
            )
            .unwrap()
        };
        let checkpoint = read_ref(&head["root_view"]["checkpoint"]);
        let state = &checkpoint["payload"]["state"];
        let state_hash = state["digest"]
            .as_str()
            .unwrap()
            .strip_prefix("blob:")
            .unwrap();
        let state_path = VirtualPath::new(
            StorageScheme::Project,
            format!(".cell/objects/{}/{state_hash}", &state_hash[..2]),
        )
        .unwrap();
        let (profile_ok, profile_work, _, profile_fired) = cold_all_flags(
            &run,
            asset,
            &expected,
            &state_path,
            true,
            false,
            false,
            true,
            2,
            Some(Arc::new(AtomicU64::new(8 << 20))),
        )
        .await;
        println!(
            "UI_SAVED_IMAGE_PROFILE result={profile_ok} fired={profile_fired} prepares={}",
            profile_work.authoring_prepares
        );
        assert!(!profile_ok && profile_fired);
        assert!(profile_work.authoring_prepares > 0 || profile_work.authoring_transitions > 0);
    });
}
