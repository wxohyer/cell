//! Explicit optimized acceptance measurements, never a default fixed-time gate.
//! Measures session acceptance and typed CPU projection, not input-to-visible latency.
#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]

use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_semantics::*;
use cell_storage::{MemoryStorage, OperationContext, Storage, VirtualPath};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    hint::black_box,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

const BOUNDARIES: [&str; 9] = [
    "working_state_open",
    "working_state_encode",
    "full_validate_document",
    "full_apply_action",
    "full_query_snapshot",
    "full_query_source_requirements",
    "full_action_source_requirements",
    "full_validate_relations",
    "full_referenced_assets",
];
const OPERATIONS: [&str; 5] = ["scalar", "move", "undo", "member_rename", "batch_move_16"];

#[derive(Default)]
struct Probes {
    full: [AtomicU64; 9],
    prepare: AtomicU64,
    transition: AtomicU64,
    storage_reads: AtomicU64,
    storage_writes: AtomicU64,
}
impl Probes {
    fn hit(&self, index: usize) {
        self.full[index].fetch_add(1, Ordering::Relaxed);
    }
    fn reset(&self) {
        for count in self.full.iter().chain([
            &self.prepare,
            &self.transition,
            &self.storage_reads,
            &self.storage_writes,
        ]) {
            count.store(0, Ordering::Relaxed);
        }
    }
    fn snapshot(&self) -> serde_json::Value {
        let full: BTreeMap<_, _> = BOUNDARIES
            .iter()
            .zip(&self.full)
            .map(|(name, count)| (*name, count.load(Ordering::Relaxed)))
            .collect();
        serde_json::json!({"full_boundaries":full,
            "typed_prepare":self.prepare.load(Ordering::Relaxed),
            "typed_transition":self.transition.load(Ordering::Relaxed),
            "storage_reads":self.storage_reads.load(Ordering::Relaxed),
            "storage_writes":self.storage_writes.load(Ordering::Relaxed),
            "private_internal_codec_counters":null})
    }
    fn assert_warm(&self) {
        for (name, count) in BOUNDARIES.iter().zip(&self.full) {
            assert_eq!(count.load(Ordering::Relaxed), 0, "warm boundary {name}");
        }
        assert_eq!(self.storage_reads.load(Ordering::Relaxed), 0);
        assert_eq!(self.storage_writes.load(Ordering::Relaxed), 0);
        assert!(self.prepare.load(Ordering::Relaxed) > 0);
        assert!(self.transition.load(Ordering::Relaxed) > 0);
    }
}

struct ObservedState {
    inner: Arc<dyn ProjectDomainWorkingState>,
    probes: Arc<Probes>,
}
impl ProjectDomainWorkingState for ObservedState {
    fn schema(&self) -> &str {
        self.inner.schema()
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        self.inner.as_any()
    }
    fn encoded_size_upper_bound(&self) -> usize {
        self.inner.encoded_size_upper_bound()
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        self.inner.referenced_assets()
    }
    fn prepare_action(
        &self,
        asset: db::AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        self.probes.prepare.fetch_add(1, Ordering::Relaxed);
        self.inner.prepare_action(asset, revision, request)
    }
    fn transition(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        self.probes.transition.fetch_add(1, Ordering::Relaxed);
        Ok(Arc::new(Self {
            inner: self.inner.transition(delta, reverse)?,
            probes: self.probes.clone(),
        }))
    }
    fn encode(&self) -> Vec<u8> {
        self.probes.hit(1);
        self.inner.encode()
    }
}

struct ObservedAdapter {
    inner: BlueprintProjectAdapter,
    probes: Arc<Probes>,
}
impl ProjectDomainAdapter for ObservedAdapter {
    fn domain(&self) -> SemanticName {
        self.inner.domain()
    }
    fn supports(&self, kind: &db::AssetKind) -> bool {
        self.inner.supports(kind)
    }
    fn create_document(&self, asset: db::AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        self.inner.create_document(asset)
    }
    fn operation_schema(&self) -> Result<ProjectDomainSchema, ProjectCommandError> {
        self.inner.operation_schema()
    }
    fn working_state_schema(&self) -> Option<&str> {
        self.inner.working_state_schema()
    }
    fn open_working_state(
        &self,
        asset: db::AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        self.probes.hit(0);
        self.inner.open_working_state(asset, bytes).map(|state| {
            state.map(|inner| {
                Arc::new(ObservedState {
                    inner,
                    probes: self.probes.clone(),
                }) as Arc<dyn ProjectDomainWorkingState>
            })
        })
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.probes.hit(2);
        self.inner.validate_document(bytes)
    }
    fn apply_action(
        &self,
        asset: db::AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        self.probes.hit(3);
        self.inner.apply_action(asset, bytes, revision, request)
    }
    fn apply_action_with_sources(
        &self,
        asset: db::AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        sources: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        self.probes.hit(3);
        self.inner
            .apply_action_with_sources(asset, bytes, revision, request, sources)
    }
    fn query_snapshot_with_project(
        &self,
        project: db::ProjectId,
        asset: db::AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        self.probes.hit(4);
        self.inner
            .query_snapshot_with_project(project, asset, bytes, revision)
    }
    fn query_snapshot_with_sources(
        &self,
        project: db::ProjectId,
        asset: db::AssetId,
        bytes: &[u8],
        revision: u64,
        sources: &ProjectDomainDescriptors,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        self.probes.hit(4);
        self.inner
            .query_snapshot_with_sources(project, asset, bytes, revision, sources)
    }
    fn query_source_requirements(
        &self,
        asset: db::AssetId,
        bytes: &[u8],
        sources: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        self.probes.hit(5);
        self.inner.query_source_requirements(asset, bytes, sources)
    }
    fn action_source_requirements(
        &self,
        asset: db::AssetId,
        bytes: &[u8],
        request: &SemanticActionRequest,
        sources: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        self.probes.hit(6);
        self.inner
            .action_source_requirements(asset, bytes, request, sources)
    }
    fn validates_relations(&self) -> bool {
        self.inner.validates_relations()
    }
    fn validate_relations(
        &self,
        asset: db::AssetId,
        bytes: &[u8],
        sources: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        self.probes.hit(7);
        self.inner.validate_relations(asset, bytes, sources)
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        self.probes.hit(8);
        self.inner.referenced_assets(bytes)
    }
}

struct ObservedStorage {
    inner: MemoryStorage,
    probes: Arc<Probes>,
}
impl Storage for ObservedStorage {
    fn capabilities(
        &self,
        scheme: cell_storage::StorageScheme,
    ) -> Result<cell_storage::StorageCapabilities, cell_storage::StorageError> {
        self.inner.capabilities(scheme)
    }
    fn read(
        &self,
        path: &VirtualPath,
        context: &OperationContext,
    ) -> Result<Vec<u8>, cell_storage::StorageError> {
        self.probes.storage_reads.fetch_add(1, Ordering::Relaxed);
        self.inner.read(path, context)
    }
    fn read_range(
        &self,
        path: &VirtualPath,
        range: cell_storage::ByteRange,
        context: &OperationContext,
    ) -> Result<Vec<u8>, cell_storage::StorageError> {
        self.probes.storage_reads.fetch_add(1, Ordering::Relaxed);
        self.inner.read_range(path, range, context)
    }
    fn metadata(
        &self,
        path: &VirtualPath,
    ) -> Result<cell_storage::StorageMetadata, cell_storage::StorageError> {
        self.probes.storage_reads.fetch_add(1, Ordering::Relaxed);
        self.inner.metadata(path)
    }
    fn list(
        &self,
        path: &VirtualPath,
    ) -> Result<Vec<cell_storage::StorageMetadata>, cell_storage::StorageError> {
        self.probes.storage_reads.fetch_add(1, Ordering::Relaxed);
        self.inner.list(path)
    }
    fn write_atomic(
        &self,
        path: &VirtualPath,
        bytes: &[u8],
        context: &OperationContext,
    ) -> Result<(), cell_storage::StorageError> {
        self.probes.storage_writes.fetch_add(1, Ordering::Relaxed);
        self.inner.write_atomic(path, bytes, context)
    }
    fn apply_batch_atomic(
        &self,
        mutations: &[cell_storage::StorageMutation],
        context: &OperationContext,
    ) -> Result<(), cell_storage::StorageError> {
        self.probes.storage_writes.fetch_add(1, Ordering::Relaxed);
        self.inner.apply_batch_atomic(mutations, context)
    }
    fn copy(
        &self,
        source: &VirtualPath,
        target: &VirtualPath,
        context: &OperationContext,
    ) -> Result<(), cell_storage::StorageError> {
        self.probes.storage_writes.fetch_add(1, Ordering::Relaxed);
        self.inner.copy(source, target, context)
    }
    fn move_path(
        &self,
        source: &VirtualPath,
        target: &VirtualPath,
        context: &OperationContext,
    ) -> Result<(), cell_storage::StorageError> {
        self.probes.storage_writes.fetch_add(1, Ordering::Relaxed);
        self.inner.move_path(source, target, context)
    }
    fn remove(&self, path: &VirtualPath) -> Result<(), cell_storage::StorageError> {
        self.probes.storage_writes.fetch_add(1, Ordering::Relaxed);
        self.inner.remove(path)
    }
    fn flush(&self, scheme: cell_storage::StorageScheme) -> Result<(), cell_storage::StorageError> {
        self.probes.storage_writes.fetch_add(1, Ordering::Relaxed);
        self.inner.flush(scheme)
    }
}

fn name(key: &str) -> SemanticName {
    key.parse().unwrap()
}
fn output() -> PathBuf {
    std::env::var_os("BLUEPRINT_PERF_OUTPUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/Volumes/App/codex/cell-blueprint-refactor/perf"))
}
fn artifact(filename: &str, value: &impl Serialize) {
    std::fs::create_dir_all(output()).unwrap();
    std::fs::write(
        output().join(filename),
        serde_json::to_vec_pretty(value).unwrap(),
    )
    .unwrap();
}
fn setting(key: &str, default: usize) -> usize {
    std::env::var(key)
        .ok()
        .map(|value| value.parse().expect("integer benchmark setting"))
        .unwrap_or(default)
}

struct Fixture {
    session: ProjectResourceSession<ObservedStorage, SequenceIdGenerator>,
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
    asset: db::AssetId,
    target: GraphTarget,
    scalar: NodeId,
    movement: NodeId,
    batch: Vec<NodeId>,
    variable: VariableId,
    probes: Arc<Probes>,
}
impl Fixture {
    async fn new(count: usize) -> Self {
        assert!([1000, 4096].contains(&count));
        let mut ids = SequenceIdGenerator::new(250_000_000);
        let asset = ids.generate();
        let mut definition = BlueprintDefinition::new(ids.generate());
        let graph = ids.generate();
        let mut data = GraphData::default();
        for index in 0..count {
            data.push_node(
                NodeData::new(ids.generate(), NodeTemplate::Float),
                [index as f32, 8.],
            );
        }
        let scalar = data.nodes[count / 2].id;
        let movement = data.nodes[count / 2 + 1].id;
        let batch = data.nodes.iter().take(16).map(|node| node.id).collect();
        let variable = ids.generate();
        definition.variables.push(VariableDeclaration {
            id: variable,
            name: "Counter".into(),
            data_type: PinType::Number,
            default: AuthorValue::Number(0.),
        });
        definition.graphs.push(GraphDefinition {
            id: graph,
            name: "Performance".into(),
            locals: vec![],
            data,
        });
        definition.main_event_graph = Some(graph);
        let target = GraphTarget::Definition {
            definition: definition.id,
            graph,
        };
        definition.validate(Default::default()).unwrap();
        let doc = BlueprintProgramDocument::new(
            BehaviorAttachment::from_inline(
                ids.generate(),
                EmbeddedBehavior {
                    definition,
                    slot: Default::default(),
                },
            ),
            graph,
        );
        let mut ids = SequenceIdGenerator::new(260_000_000);
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = db::ResourceCatalog::new(ids.generate(), "Warm Blueprint performance");
        let scope = db::project_scope(&catalog).unwrap();
        for capability in [
            "asset.view",
            "project.domain.edit",
            "project.domain.commit",
            "project.checkpoint",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let now = chrono::Utc::now();
        catalog.assets.insert(
            asset,
            db::AssetRecord {
                id: asset,
                kind: db::AssetKind::Blueprint,
                path: db::AssetPath::new("Blueprints/Performance.bp").unwrap(),
                display_name: "Performance".into(),
                tags: BTreeSet::new(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            },
        );
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies.insert(
            asset,
            ProjectWorkingCopy {
                domain: "cell.blueprint".into(),
                revision: 0,
                dirty: true,
                bytes: encode_program(&doc).unwrap().into(),
            },
        );
        let probes = Arc::new(Probes::default());
        let storage = ObservedStorage {
            inner: MemoryStorage::default(),
            probes: probes.clone(),
        };
        let mut session = ProjectResourceSession::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            ids,
            Default::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(ObservedAdapter {
                inner: BlueprintProjectAdapter::new(),
                probes: probes.clone(),
            }))
            .unwrap();
        Self {
            session,
            principal,
            ids: SequenceIdGenerator::new(270_000_000),
            asset,
            target,
            scalar,
            movement,
            batch,
            variable,
            probes,
        }
    }
    fn request(&mut self, operation: usize, cycle: usize) -> ProjectSessionEditRequest {
        let point = cycle as f64 + 200.;
        let GraphTarget::Definition { definition, .. } = self.target;
        let (target, key, arguments) = match operation {
            0 => (
                node_semantic_ref(self.asset.into_raw(), self.target, self.scalar),
                "blueprint.property_set",
                BTreeMap::from([
                    (
                        name("blueprint.property_name"),
                        SemanticValue::Text("blueprint.value".into()),
                    ),
                    (
                        name("blueprint.property_value"),
                        SemanticValue::Number(cycle as f64 + 2.),
                    ),
                ]),
            ),
            1 => (
                node_semantic_ref(self.asset.into_raw(), self.target, self.movement),
                "blueprint.node_move",
                BTreeMap::from([
                    (name("blueprint.position_x"), SemanticValue::Number(point)),
                    (
                        name("blueprint.position_y"),
                        SemanticValue::Number(point + 20.),
                    ),
                ]),
            ),
            3 => (
                behavior::member_ref(
                    self.asset.into_raw(),
                    definition,
                    "variables",
                    self.variable,
                ),
                "behavior.variable_set",
                BTreeMap::from([(
                    name("behavior.name"),
                    SemanticValue::Text(format!("Counter-{cycle}")),
                )]),
            ),
            4 => (
                graph_semantic_ref(self.asset.into_raw(), self.target),
                "blueprint.nodes_move",
                BTreeMap::from([
                    (
                        name("blueprint.nodes"),
                        SemanticValue::List(
                            self.batch
                                .iter()
                                .map(|id| {
                                    SemanticValue::Reference(Box::new(node_semantic_ref(
                                        self.asset.into_raw(),
                                        self.target,
                                        *id,
                                    )))
                                })
                                .collect(),
                        ),
                    ),
                    (
                        name("blueprint.positions"),
                        SemanticValue::List(
                            self.batch
                                .iter()
                                .enumerate()
                                .map(|(index, _)| {
                                    SemanticValue::List(vec![
                                        SemanticValue::Number(point + index as f64),
                                        SemanticValue::Number(point + 40.),
                                    ])
                                })
                                .collect(),
                        ),
                    ),
                ]),
            ),
            2 => (
                graph_semantic_ref(self.asset.into_raw(), self.target),
                "unused",
                BTreeMap::new(),
            ),
            _ => unreachable!(),
        };
        let command = if operation == 2 {
            ProjectCommand::Undo
        } else {
            ProjectCommand::ApplySemanticAction {
                asset: self.asset,
                request: SemanticActionRequest {
                    request_id: self.ids.generate(),
                    target,
                    operation: name(key),
                    arguments,
                    expected_revision: Some(
                        self.session.state().working_copies[&self.asset].revision,
                    ),
                    dry_run: false,
                },
            }
        };
        ProjectSessionEditRequest {
            expected: self.session.edit_cursor(),
            command: ProjectCommandRequest {
                command_id: self.ids.generate(),
                expected_revision: self.session.revision(),
                principal: self.principal.clone(),
                label: "Warm Blueprint performance".into(),
                merge_key: None,
                dry_run: false,
                command,
            },
        }
    }
    async fn accept(&mut self, operation: usize, cycle: usize) -> Sample {
        let request = self.request(operation, cycle);
        let start = Instant::now();
        let result = self.session.accept_in_session(&request).await;
        let accept_ns = start.elapsed().as_nanos() as u64;
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            result.diagnostics
        );
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        assert!(
            !result.changes.is_empty(),
            "measurement must be a real author change"
        );
        assert_eq!(result.from.seq + 1, result.to.seq);
        let projection = Instant::now();
        let image = self
            .session
            .session_author_image(
                &self.principal,
                self.session.state().catalog.project_id,
                self.asset,
                self.session.revision(),
                self.session.edit_cursor(),
                32 * 1024 * 1024,
            )
            .unwrap();
        assert!(!image.document.bytes.is_materialized());
        if operation == 3 {
            let definition = project_working_definition(&image.document.bytes).unwrap();
            black_box(&definition.variable(self.variable).unwrap().name);
        } else {
            let graph = project_working_graph(&image.document.bytes, self.target).unwrap();
            if operation == 2 || operation == 4 {
                for node in &self.batch {
                    black_box(graph.node_view(*node).unwrap());
                }
            } else {
                black_box(
                    graph
                        .node_view(if operation == 0 {
                            self.scalar
                        } else {
                            self.movement
                        })
                        .unwrap(),
                );
            }
        }
        Sample {
            operation,
            accept_ns,
            projection_ns: projection.elapsed().as_nanos() as u64,
            accept_through_projection_ns: start.elapsed().as_nanos() as u64,
        }
    }
    async fn warm(&mut self) {
        for cycle in 0..20 {
            for operation in [0, 1, 3, 4, 2] {
                self.accept(operation, cycle).await;
            }
        }
        // Clear prewarm recovery frames without publishing the Project Head.
        assert_eq!(
            self.session.flush_recovery().await.unwrap(),
            self.session.edit_cursor().seq
        );
        self.probes.reset();
    }
}

#[derive(Clone, Serialize)]
struct Sample {
    operation: usize,
    accept_ns: u64,
    projection_ns: u64,
    accept_through_projection_ns: u64,
}
fn quantiles(mut values: Vec<u64>) -> serde_json::Value {
    values.sort_unstable();
    assert!(!values.is_empty());
    let percentile =
        |p: usize| values[(values.len() * p).div_ceil(100).saturating_sub(1)] as f64 / 1_000_000.;
    serde_json::json!({"n":values.len(), "p50_ms":percentile(50), "p95_ms":percentile(95), "p99_ms":percentile(99),
        "min_ms":values[0] as f64 / 1_000_000., "max_ms":values[values.len()-1] as f64 / 1_000_000.,
        "p99_over_1ms":percentile(99) > 1.})
}
fn summary(samples: &[Sample]) -> serde_json::Value {
    let rows: Vec<_> = OPERATIONS.iter().enumerate().map(|(index, operation)| {
        let selected: Vec<_> = samples.iter().filter(|sample| sample.operation == index).collect();
        serde_json::json!({"operation":operation,
            "accept":quantiles(selected.iter().map(|sample| sample.accept_ns).collect()),
            "typed_projection":quantiles(selected.iter().map(|sample| sample.projection_ns).collect()),
            "accept_through_projection":quantiles(selected.iter().map(|sample| sample.accept_through_projection_ns).collect())})
    }).collect();
    serde_json::json!(rows)
}

fn optimized_build() -> bool {
    !cfg!(debug_assertions)
}

#[test]
#[ignore = "explicit release run: five 10,000-accepted-operation batches per node count"]
fn warm_edit_acceptance_distributions() {
    assert!(
        optimized_build(),
        "use --release or a release-derived profile"
    );
    let batches = setting("BLUEPRINT_PERF_BATCHES", 5);
    let operations = setting("BLUEPRINT_PERF_OPERATIONS", 10_000);
    assert!(
        (1..=5).contains(&batches)
            && (100..=10_000).contains(&operations)
            && operations.is_multiple_of(5)
    );
    pollster::block_on(async {
        let mut combined = Vec::new();
        for nodes in [1000, 4096] {
            let mut all = Vec::new();
            let mut batch_results = Vec::new();
            for batch in 0..batches {
                let mut fixture = Fixture::new(nodes).await;
                fixture.warm().await;
                let published = fixture.session.revision();
                let cursor = fixture.session.edit_cursor();
                let mut samples = Vec::with_capacity(operations);
                for cycle in 0..operations / 5 {
                    // Rotate independent groups while always undoing the paired 16-node move.
                    for offset in 0..4 {
                        match (batch + offset) % 4 {
                            0 => samples.push(fixture.accept(0, cycle).await),
                            1 => samples.push(fixture.accept(1, cycle).await),
                            2 => samples.push(fixture.accept(3, cycle).await),
                            _ => {
                                samples.push(fixture.accept(4, cycle).await);
                                samples.push(fixture.accept(2, cycle).await);
                            }
                        }
                    }
                }
                assert_eq!(
                    fixture.session.edit_cursor().seq - cursor.seq,
                    operations as u64
                );
                assert_eq!(fixture.session.revision(), published);
                fixture.probes.assert_warm();
                let row = serde_json::json!({"nodes":nodes, "batch":batch, "accepted_operations":samples.len(),
                    "operation_order_rotation":batch % 4, "summary":summary(&samples), "probes":fixture.probes.snapshot()});
                println!("BATCH {}", serde_json::to_string(&row).unwrap());
                artifact(&format!("samples-{nodes}-{batch}.json"), &samples);
                batch_results.push(row);
                all.extend(samples);
            }
            combined.push(serde_json::json!({"nodes":nodes,"accepted_operations":all.len(),"summary":summary(&all),"batches":batch_results}));
        }
        let report = serde_json::json!({"profile":"optimized release; debug symbols optional", "schema_version":program_document::BLUEPRINT_PROGRAM_SCHEMA_VERSION,
            "batches_per_node_count":batches, "accepted_operations_per_batch":operations,
            "percentile_method":"nearest-rank over observed samples", "user_input_to_visible_ms":null,
            "timed_scope":"accept_in_session; separately lease + touched-node/member CPU projection; request construction/warmup/recovery flush/assertions/teardown excluded from accept timer",
            "projection_limit":"no UI installation, input dispatch, layout, painting, GPU present or frame scheduling measured",
            "probe_limit":"public adapter/state/storage boundaries only; private internal codec counters inaccessible from integration tests",
            "results":combined});
        artifact("report.json", &report);
    });
}

#[test]
#[ignore = "one explicit native sampling-profiler run, isolated from latency distributions"]
fn profile_warm_4096_scalar_once() {
    assert!(optimized_build(), "profile the optimized binary");
    pollster::block_on(async {
        let mut fixture = Fixture::new(4096).await;
        fixture.warm().await;
        println!("PROFILE_READY pid={}", std::process::id());
        if let Some(marker) = std::env::var_os("BLUEPRINT_PERF_PROFILE_START") {
            let marker = PathBuf::from(marker);
            std::fs::write(
                marker.with_extension("ready"),
                std::process::id().to_string(),
            )
            .unwrap();
            let waiting = Instant::now();
            while !marker.exists() {
                assert!(
                    waiting.elapsed() < Duration::from_secs(30),
                    "profiler start gate timed out"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        } else {
            std::thread::sleep(Duration::from_secs(2));
        }
        let start = Instant::now();
        for index in 0..10_000 {
            black_box(fixture.accept(0, index).await);
        }
        fixture.probes.assert_warm();
        artifact(
            "profile-workload.json",
            &serde_json::json!({"nodes":4096,"accepted_scalar_operations":10_000,
            "elapsed_ms":start.elapsed().as_secs_f64()*1000.,"probes":fixture.probes.snapshot(),"profiling_overhead_excluded_from_distribution_report":true}),
        );
        println!("PROFILE_DONE");
        // Keep the process alive so a sampler can finalize without teardown stacks.
        std::thread::sleep(Duration::from_secs(5));
    });
}
