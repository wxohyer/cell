//! Current Reference Provider/lease regressions replacing obsolete recovery-segment fixtures.
use crate::{UiProjectAdapter, layout_document::LayoutDocument};
use blueprint_definition::{AuthorValue, NodeProperty, NodeTemplate, PinType};
use blueprint_editor::GraphTarget;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRef, SemanticValue};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

// This observer delegates the production Reference contracts unchanged. Its
// counter records whole-host boundaries only; it is not a writer credential.
struct ObservedAdapter {
    inner: UiProjectAdapter,
    full: Arc<AtomicUsize>,
}
macro_rules! forward {
    (fn $method:ident(&self $(, $arg:ident: $ty:ty)*) -> $ret:ty) => {
        fn $method(&self $(, $arg: $ty)*) -> $ret {
            self.inner.$method($($arg),*)
        }
    };
}
macro_rules! observe {
    (fn $method:ident(&self $(, $arg:ident: $ty:ty)*) -> $ret:ty) => {
        fn $method(&self $(, $arg: $ty)*) -> $ret {
            self.full.fetch_add(1, Ordering::SeqCst);
            self.inner.$method($($arg),*)
        }
    };
}
impl ProjectDomainAdapter for ObservedAdapter {
    forward!(fn domain(&self) -> SemanticName);
    forward!(fn supports(&self, kind: &AssetKind) -> bool);
    forward!(fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError>);
    forward!(fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor>);
    forward!(fn initial_document_size_upper_bound(&self) -> Option<usize>);
    forward!(fn duplicate_document_size_upper_bound(&self, input_len: usize) -> Option<usize>);
    forward!(fn working_state_schema(&self) -> Option<&str>);
    forward!(fn prepare_environment(&self, budget: &mut dyn ProjectDomainPreparationBudget) -> Result<(), ProjectCommandError>);
    forward!(fn working_state_open_upper_bound(&self, asset: AssetId, bytes: &[u8], budget: &mut dyn ProjectDomainPreparationBudget) -> Result<Option<ProjectDomainWorkingStateOpenUpperBound>, ProjectCommandError>);
    forward!(fn conservative_working_state_open_budget(&self) -> bool);
    forward!(fn uses_conservative_retained_open_settlement(&self) -> bool);
    forward!(fn cold_ready_rules_epoch(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>>);
    forward!(fn supports_ready_cold_material_reuse(&self) -> bool);
    forward!(fn supports_independent_working_read(&self, asset: AssetId, root: &dyn ProjectDomainWorkingState) -> bool);
    forward!(fn query_working_page(&self, project: db::ProjectId, asset: AssetId, revision: u64, root: &dyn ProjectDomainWorkingState, query: &cell_semantics::SemanticQuery, offset: usize, limit: usize, projection: Option<&ProjectDomainProjection>, budget: &mut dyn ProjectDomainPreparationBudget) -> Result<Option<(cell_semantics::SemanticSnapshot, usize)>, ProjectCommandError>);
    forward!(fn supports_retained_working_state_open(&self) -> bool);
    forward!(fn validate_retained_working_state_open(&self, asset: AssetId, bytes: &[u8], retained: &dyn ProjectDomainWorkingState) -> Result<Option<(db::BlobId, u64)>, ProjectCommandError>);
    forward!(fn validate_retained_working_state_open_with_usage(&self, asset: AssetId, bytes: &[u8], retained: &dyn ProjectDomainWorkingState) -> Result<Option<ProjectDomainRetainedOpenReport>, ProjectCommandError>);
    observe!(fn open_working_state(&self, asset: AssetId, bytes: &[u8]) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError>);
    observe!(fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError>);
    observe!(fn canonical_image_bytes(&self, asset: AssetId, bytes: &[u8]) -> Result<Vec<u8>, ProjectCommandError>);
    observe!(fn referenced_assets(&self, bytes: &[u8]) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError>);
    forward!(fn validates_relations(&self) -> bool);
    observe!(fn validate_relations(&self, asset: AssetId, bytes: &[u8], sources: &ProjectDomainDescriptors) -> Result<ProjectDomainRelationCheck, ProjectCommandError>);
    observe!(fn query_source_requirements(&self, asset: AssetId, bytes: &[u8], sources: &ProjectDomainDescriptors) -> Result<ProjectDomainRelationCheck, ProjectCommandError>);
    observe!(fn action_source_requirements(&self, asset: AssetId, bytes: &[u8], request: &SemanticActionRequest, sources: &ProjectDomainDescriptors) -> Result<ProjectDomainRelationCheck, ProjectCommandError>);
    observe!(fn query_snapshot_with_project(&self, project: db::ProjectId, asset: AssetId, bytes: &[u8], revision: u64) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError>);
    observe!(fn query_snapshot_with_sources(&self, project: db::ProjectId, asset: AssetId, bytes: &[u8], revision: u64, sources: &ProjectDomainDescriptors) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError>);
    observe!(fn apply_action(&self, asset: AssetId, bytes: &[u8], revision: u64, request: &SemanticActionRequest) -> Result<ProjectDomainApplyResult, ProjectCommandError>);
    observe!(fn apply_action_with_sources(&self, asset: AssetId, bytes: &[u8], revision: u64, request: &SemanticActionRequest, sources: &ProjectDomainDescriptors) -> Result<ProjectDomainApplyResult, ProjectCommandError>);
    observe!(fn apply_action_with_context(&self, asset: AssetId, bytes: &[u8], revision: u64, request: &SemanticActionRequest, sources: &ProjectDomainDescriptors, context: &ProjectDomainActionContext<'_>) -> Result<ProjectDomainApplyResult, ProjectCommandError>);
    forward!(fn operation_schema(&self) -> Result<ProjectDomainSchema, ProjectCommandError>);
    forward!(fn supports_incremental_action(&self, request: &SemanticActionRequest) -> bool);
    forward!(fn typed_action_upper_bound(&self, asset: AssetId, source: &dyn ProjectDomainWorkingState, revision: u64, request: &SemanticActionRequest, request_bytes: u64) -> Result<Option<ProjectDomainTypedActionUpperBound>, ProjectCommandError>);
    forward!(fn supports_full_action(&self, request: &SemanticActionRequest) -> bool);
    forward!(fn full_action_upper_bound(&self, asset: AssetId, source: &dyn ProjectDomainWorkingState, revision: u64, request: &SemanticActionRequest, request_bytes: u64) -> Result<Option<ProjectDomainFullActionUpperBound>, ProjectCommandError>);
    forward!(fn validate_full_action(&self, asset: AssetId, source: &dyn ProjectDomainWorkingState, revision: u64, request: &SemanticActionRequest) -> Result<(), ProjectCommandError>);
    forward!(fn requires_local_identity_allocation(&self, request: &SemanticActionRequest) -> bool);
    forward!(fn supports_byte_noop_action(&self, request: &SemanticActionRequest) -> bool);
    forward!(fn supports_noop_action(&self, request: &SemanticActionRequest) -> bool);
    forward!(fn supports_retained_cause_validation(&self) -> bool);
    forward!(fn supports_same_job_delta_transition_reuse(&self) -> bool);
    forward!(fn supports_same_job_saved_image_reuse(&self) -> bool);
    forward!(fn supports_same_job_frozen_save_reuse(&self) -> bool);
    forward!(fn supports_same_job_checkpoint_save_reuse(&self) -> bool);
    forward!(fn validate_persisted_delta(&self, asset: AssetId, schema: &str, delta: &Value) -> Result<(), ProjectCommandError>);
    observe!(fn validate_commit(&self, bytes: &[u8]) -> Result<(), ProjectCommandError>);
}

fn directory(name: &str) -> PathBuf {
    let run =
        PathBuf::from("/Volumes/App/codex/cell-parabola-initial-20261106/ui-reference-regressions")
            .join(format!(
                "{name}-{}",
                SystemIdGenerator.generate::<ProjectCommandId>()
            ));
    std::fs::create_dir_all(&run).unwrap();
    run
}
fn provider(run: &Path, adapter: Arc<dyn ProjectDomainAdapter>) -> ProjectStoreProviderHandle {
    let p: ProjectStoreProviderHandle = Arc::new(
        DesktopProjectStoreProvider::with_user_state_root(run.join("user-state")),
    );
    p.register_domain_adapters(vec![adapter]).unwrap();
    p
}
async fn create(
    run: &Path,
    adapter: Arc<dyn ProjectDomainAdapter>,
) -> (ProjectStoreProviderHandle, ProjectSessionHandle, AssetId) {
    let p = provider(run, adapter);
    let s = ProjectLifecycleCommands::trusted_local(p.as_ref())
        .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: "Current Reference regression".into(),
            locator: Some(ProjectLocator::DesktopPath(run.join("Current.cell"))),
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
            kind: AssetKind::Custom("ui".into()),
        },
    )
    .await;
    let asset = *s.current_catalog().unwrap().assets.keys().next().unwrap();
    (p, s, asset)
}
async fn execute(s: &ProjectSessionHandle, command: ProjectCommand) -> ProjectSessionEditResult {
    let operation = match &command {
        ProjectCommand::ApplySemanticAction { request, .. } => request.operation.to_string(),
        ProjectCommand::Undo => "Undo".into(),
        ProjectCommand::Redo => "Redo".into(),
        ProjectCommand::CreateAsset { .. } => "CreateAsset".into(),
        _ => "Other project command".into(),
    };
    let before = s.edit_cursor().unwrap();
    let result = s
        .accept_session_edit(
            SystemIdGenerator.generate(),
            command,
            "Reference regression".into(),
            s.current_project_revision().unwrap(),
            before,
        )
        .await
        .unwrap();
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "operation={operation} from={before:?}: {:?}",
        result.diagnostics
    );
    assert_eq!(result.to.seq, before.seq + 1);
    result
}
fn lease(s: &ProjectSessionHandle, asset: AssetId) -> ProjectAuthorRootLease {
    s.session_author_root_lease(
        s.manifest().project_id,
        asset,
        s.current_project_revision().unwrap(),
        s.edit_cursor().unwrap(),
        64 << 20,
    )
    .unwrap()
}
fn semantic(
    s: &ProjectSessionHandle,
    asset: AssetId,
    target: SemanticRef,
    operation: &str,
    args: Vec<(&str, SemanticValue)>,
) -> ProjectCommand {
    ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target,
            operation: operation.parse().unwrap(),
            arguments: args
                .into_iter()
                .map(|(k, v)| (k.parse().unwrap(), v))
                .collect(),
            expected_revision: Some(lease(s, asset).author_revision()),
            dry_run: false,
        },
    }
}
async fn verified_noop(s: &ProjectSessionHandle, asset: AssetId, command: ProjectCommand) {
    let before = author(s, asset).await.0;
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    let revision = s.current_project_revision().unwrap();
    let result = s
        .accept_session_edit(
            SystemIdGenerator.generate(),
            command,
            "Reference regression".into(),
            revision,
            cursor,
        )
        .await
        .unwrap();
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "verified no-op must be consumed as original accepted result: {:?}",
        result.diagnostics
    );
    assert_eq!(result.from, cursor);
    assert_eq!(result.to, cursor);
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    assert_eq!(s.current_project_revision().unwrap(), revision);
    assert_eq!(author(s, asset).await.0, before);
}
async fn action(
    s: &ProjectSessionHandle,
    asset: AssetId,
    target: SemanticRef,
    operation: &str,
    args: Vec<(&str, SemanticValue)>,
) {
    execute(s, semantic(s, asset, target, operation, args)).await;
}
async fn author(s: &ProjectSessionHandle, asset: AssetId) -> (Vec<u8>, LayoutDocument) {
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
    let bytes = a.document.bytes.materialize(8 << 20).unwrap().to_vec();
    let doc = UiProjectAdapter::new().decode_layout(&bytes).unwrap();
    (bytes, doc)
}
async fn save(s: &ProjectSessionHandle) {
    let history = s.history_state().unwrap();
    let plan = s
        .prepare_session_save_scoped_with_history(
            SystemIdGenerator.generate(),
            ProjectSessionSaveScope::Project,
            ProjectSessionSaveHistory::Preserve,
            "Save current Reference".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    let saved = s.apply_prepared_session_save(plan).await.unwrap();
    assert_eq!(
        saved.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        saved.command.diagnostics
    );
    assert_eq!(
        s.history_state().unwrap(),
        history,
        "Preserve Save keeps accepted history"
    );
}
async fn reopen(
    run: &Path,
    adapter: Arc<dyn ProjectDomainAdapter>,
) -> (ProjectStoreProviderHandle, ProjectSessionHandle) {
    let p = provider(run, adapter);
    let s = p
        .open_project(
            ProjectLocator::DesktopPath(run.join("Current.cell")),
            ProjectAccessMode::Writable,
        )
        .await
        .unwrap();
    (p, s)
}
fn host_only(mut value: Value) -> Value {
    *value.pointer_mut("/attachment/source/definition").unwrap() = Value::Null;
    value
}

#[test]
fn embedded_reference_accept_undo_recovery_save_reopen_uses_zero_warm_host_codecs() {
    exercise_reference_lifecycle(true);
}
#[test]
fn direct_provider_accept_undo_recovery_save_reopen_matches_observed_contract() {
    exercise_reference_lifecycle(false);
}
fn exercise_reference_lifecycle(observed: bool) {
    pollster::block_on(async {
        let run = directory(if observed {
            "embedded"
        } else {
            "embedded-direct"
        });
        let full = Arc::new(AtomicUsize::new(0));
        let adapter: Arc<dyn ProjectDomainAdapter> = if observed {
            Arc::new(ObservedAdapter {
                inner: UiProjectAdapter::new(),
                full: full.clone(),
            })
        } else {
            Arc::new(UiProjectAdapter::new())
        };
        let (p, s, asset) = create(&run, adapter.clone()).await;
        let (_, initial) = author(&s, asset).await;
        action(
            &s,
            asset,
            crate::widget_ref(asset, initial.root),
            "ui.property_set",
            vec![
                ("ui.property_name", SemanticValue::Text("name".into())),
                (
                    "ui.property_value",
                    SemanticValue::Text("Frozen root".into()),
                ),
            ],
        )
        .await;
        action(
            &s,
            asset,
            blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
            "behavior.ensure",
            vec![],
        )
        .await;
        let (_, doc) = author(&s, asset).await;
        let def = doc
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap();
        let definition = def.id;
        let graph_id = def.graphs[0].id;
        let target = GraphTarget::Definition {
            definition,
            graph: graph_id,
        };
        let def_ref = blueprint_editor::behavior::definition_ref(asset.into_raw(), definition);
        action(
            &s,
            asset,
            def_ref.clone(),
            "behavior.variable_create",
            vec![
                ("behavior.name", SemanticValue::Text("counter".into())),
                (
                    "behavior.type",
                    blueprint_editor::public_interface::pin_type_semantic(PinType::Number),
                ),
            ],
        )
        .await;
        let (_, doc) = author(&s, asset).await;
        let variable = doc
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap()
            .variables[0]
            .id;
        action(
            &s,
            asset,
            blueprint_editor::behavior::member_ref(
                asset.into_raw(),
                definition,
                "variables",
                variable,
            ),
            "behavior.slot_initial_set",
            vec![(
                "behavior.value",
                blueprint_editor::behavior::author_value_semantic(&AuthorValue::Number(7.)),
            )],
        )
        .await;
        action(
            &s,
            asset,
            def_ref.clone(),
            "behavior.binding_create",
            vec![
                ("behavior.name", SemanticValue::Text("Host".into())),
                ("behavior.kind", SemanticValue::Text("local_target".into())),
            ],
        )
        .await;
        let (_, doc) = author(&s, asset).await;
        let binding = doc
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap()
            .bindings[0]
            .id;
        action(
            &s,
            asset,
            blueprint_editor::behavior::member_ref(
                asset.into_raw(),
                definition,
                "bindings",
                binding,
            ),
            "behavior.local_bind",
            vec![(
                "behavior.target",
                SemanticValue::Reference(Box::new(crate::widget_ref(asset, initial.root))),
            )],
        )
        .await;
        let kind = blueprint_editor::BlueprintNodeRegistry::new()
            .definition(NodeTemplate::Float)
            .kind
            .to_string();
        action(
            &s,
            asset,
            blueprint_editor::graph_semantic_ref(asset.into_raw(), target),
            "blueprint.node_create",
            vec![("blueprint.node_kind", SemanticValue::Text(kind))],
        )
        .await;
        let (original, doc) = author(&s, asset).await;
        let node = doc
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap()
            .graph(graph_id)
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.template == NodeTemplate::Float)
            .unwrap()
            .id;
        save(&s).await;
        let scalar = |value| {
            semantic(
                &s,
                asset,
                blueprint_editor::node_semantic_ref(asset.into_raw(), target, node),
                "blueprint.property_set",
                vec![
                    (
                        "blueprint.property_name",
                        SemanticValue::Text("blueprint.value".into()),
                    ),
                    ("blueprint.property_value", SemanticValue::Number(value)),
                ],
            )
        };
        verified_noop(&s, asset, scalar(1.)).await; // real factory default, zero author/history change
        execute(&s, scalar(1.25)).await;
        execute(&s, ProjectCommand::Undo).await;
        full.store(0, Ordering::SeqCst);
        crate::blueprint_incremental::reset_host_codecs_for_test();
        crate::owning_working::reset_author_work_stats();
        execute(&s, scalar(2.)).await;
        action(
            &s,
            asset,
            blueprint_editor::node_semantic_ref(asset.into_raw(), target, node),
            "blueprint.node_move",
            vec![
                ("blueprint.position_x", SemanticValue::Number(90.)),
                ("blueprint.position_y", SemanticValue::Number(50.)),
            ],
        )
        .await;
        action(
            &s,
            asset,
            blueprint_editor::behavior::member_ref(
                asset.into_raw(),
                definition,
                "variables",
                variable,
            ),
            "behavior.variable_set",
            vec![(
                "behavior.name",
                SemanticValue::Text("counter-renamed".into()),
            )],
        )
        .await;
        for _ in 0..3 {
            execute(&s, ProjectCommand::Undo).await;
        }
        for _ in 0..3 {
            execute(&s, ProjectCommand::Redo).await;
        }
        let current = lease(&s, asset);
        let component = current
            .read_component(
                s.as_ref(),
                crate::blueprint_incremental::UI_EMBEDDED_BLUEPRINT_SCHEMA,
            )
            .unwrap()
            .unwrap();
        let typed = blueprint_editor::working_definition_from_component(component).unwrap();
        let graph = typed.graph(target).unwrap();
        assert_eq!(graph.node(node).unwrap().property, NodeProperty::Float(2.));
        assert_eq!(graph.node_presentation(node).unwrap().position, [90., 50.]);
        let expected_cursor = s.edit_cursor().unwrap();
        let expected_history = s.history_state().unwrap();
        let published = s.current_project_revision().unwrap();
        assert_eq!(
            s.flush_session_recovery().await.unwrap(),
            expected_cursor.seq
        );
        let work = crate::owning_working::author_work_stats();
        crate::owning_working::stop_author_work_stats();
        assert_eq!(
            crate::blueprint_incremental::host_codecs_for_test(),
            (0, 0),
            "warm embedded shell never opens or encodes the whole host"
        );
        assert_eq!(
            full.load(Ordering::SeqCst),
            0,
            "warm adapter never invokes whole-host codec/validation/snapshot"
        );
        assert_eq!(
            (
                work.cold_opens,
                work.full_decodes,
                work.full_encodes,
                work.materializations,
                work.full_layout_clones
            ),
            (0, 0, 0, 0, 0),
            "warm root remains typed: {work:?}"
        );
        assert_eq!(
            s.current_project_revision().unwrap(),
            published,
            "RecoverySynced is not Save"
        );
        drop(current);
        drop(graph);
        drop(typed);
        drop(s);
        drop(p);
        let (p, restored) = reopen(&run, adapter.clone()).await;
        assert_eq!(restored.edit_cursor().unwrap(), expected_cursor);
        assert_eq!(restored.history_state().unwrap(), expected_history);
        assert!(lease(&restored, asset).dirty());
        let (restored_bytes, doc) = author(&restored, asset).await;
        assert_eq!(
            host_only(serde_json::from_slice(&restored_bytes).unwrap()),
            host_only(serde_json::from_slice(&original).unwrap()),
            "all host widgets/settings/slot/bindings stay exact"
        );
        let def = doc
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap();
        assert_eq!(
            def.graph(graph_id)
                .unwrap()
                .nodes
                .iter()
                .find(|n| n.id == node)
                .unwrap()
                .property,
            NodeProperty::Float(2.)
        );
        assert_eq!(
            def.variables
                .iter()
                .find(|v| v.id == variable)
                .unwrap()
                .name,
            "counter-renamed"
        );
        save(&restored).await;
        let (saved, _) = author(&restored, asset).await;
        assert!(!lease(&restored, asset).dirty());
        execute(&restored, ProjectCommand::Undo).await;
        assert_eq!(
            host_only(serde_json::from_slice(&author(&restored, asset).await.0).unwrap()),
            host_only(serde_json::from_slice(&original).unwrap())
        );
        execute(&restored, ProjectCommand::Redo).await;
        assert_eq!(author(&restored, asset).await.0, saved);
        restored.flush_session_recovery().await.unwrap();
        drop(restored);
        drop(p);
        let (_p, reopened) = reopen(&run, adapter).await;
        assert_eq!(author(&reopened, asset).await.0, saved);
        assert!(!lease(&reopened, asset).dirty());
    });
}

#[test]
fn time_picker_reference_commands_reject_invalid_and_preserve_properties_on_cold_reopen() {
    pollster::block_on(async {
        let run = directory("time-picker");
        let adapter: Arc<dyn ProjectDomainAdapter> = Arc::new(UiProjectAdapter::new());
        let (p, s, asset) = create(&run, adapter.clone()).await;
        let (_, initial) = author(&s, asset).await;
        action(
            &s,
            asset,
            crate::widget_ref(asset, initial.root),
            "ui.widget_create",
            vec![
                ("ui.widget_kind", SemanticValue::Text("TimePicker".into())),
                ("ui.name", SemanticValue::Text("clock".into())),
            ],
        )
        .await;
        let (_, initial) = author(&s, asset).await;
        let child = initial
            .nodes
            .values()
            .find(|n| n.tag == "TimePicker")
            .unwrap()
            .id;
        let edits = [
            ("size", "large"),
            ("variant", "underlined"),
            ("status", "warning"),
            ("value", "13:30:56"),
            ("format", "HH:mm"),
            ("minute-step", "15"),
            ("disabled-hours", "0,1,2"),
            ("placement", "top-right"),
        ];
        for (key, value) in edits {
            action(
                &s,
                asset,
                crate::widget_ref(asset, child),
                "ui.property_set",
                vec![
                    (
                        "ui.property_name",
                        SemanticValue::Text(format!("attribute.{key}")),
                    ),
                    ("ui.property_value", SemanticValue::Text(value.into())),
                ],
            )
            .await;
        }
        let (accepted, _) = author(&s, asset).await;
        let cursor = s.edit_cursor().unwrap();
        let revision = s.current_project_revision().unwrap();
        let history = s.history_state().unwrap();
        let invalid = semantic(
            &s,
            asset,
            crate::widget_ref(asset, child),
            "ui.property_set",
            vec![
                (
                    "ui.property_name",
                    SemanticValue::Text("attribute.minute-step".into()),
                ),
                ("ui.property_value", SemanticValue::Text("0".into())),
            ],
        );
        let rejected = s
            .accept_session_edit(
                SystemIdGenerator.generate(),
                invalid,
                "Invalid TimePicker candidate".into(),
                revision,
                cursor,
            )
            .await
            .unwrap();
        assert_ne!(rejected.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(s.edit_cursor().unwrap(), cursor);
        assert_eq!(s.current_project_revision().unwrap(), revision);
        assert_eq!(s.history_state().unwrap(), history);
        assert_eq!(author(&s, asset).await.0, accepted);
        assert_eq!(s.flush_session_recovery().await.unwrap(), cursor.seq);
        save(&s).await;
        assert!(!lease(&s, asset).dirty());
        drop(s);
        drop(p);
        let (_p, reopened) = reopen(&run, adapter).await;
        assert!(!lease(&reopened, asset).dirty());
        let (actual, doc) = author(&reopened, asset).await;
        assert_eq!(actual, accepted);
        for (key, value) in edits {
            assert_eq!(doc.nodes[&child].attributes[key], value);
        }
        assert_eq!(
            doc.nodes.keys().collect::<Vec<_>>(),
            initial.nodes.keys().collect::<Vec<_>>()
        );
    });
}

#[path = "current_birth_scope_tests.rs"]
mod current_birth_scope_tests;
