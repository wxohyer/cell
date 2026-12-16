//! Real program move proofs; no Editor cache is used as author authority.
#[path = "support/format_environment.rs"]
mod format_environment;
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDomainAdapter, ProjectDomainDeltaResult, ProjectDomainWorkingState};
use cell_semantics::{SemanticActionRequest, SemanticChange, SemanticValue};
use format_environment::prepared_adapter;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
// The codec observer is process-wide. Serialize this target's observer windows.
static WINDOW: Mutex<()> = Mutex::new(());
fn asset() -> db::AssetId {
    SequenceIdGenerator::new(831_000_000).generate()
}
fn definition_mut(doc: &mut BlueprintProgramDocument) -> &mut BlueprintDefinition {
    match &mut doc.attachment.source {
        BehaviorSource::Inline { definition } => definition,
        _ => panic!("real inline starter required"),
    }
}
fn graph_mut(doc: &mut BlueprintProgramDocument, graph: GraphId) -> &mut GraphData {
    &mut definition_mut(doc)
        .graphs
        .iter_mut()
        .find(|candidate| candidate.id == graph)
        .unwrap()
        .data
}
fn starter() -> (db::AssetId, BlueprintProgramDocument) {
    let a = asset();
    let bytes = prepared_adapter().create_document(a).unwrap();
    (a, decode_program(&bytes).unwrap())
}
fn node(doc: &BlueprintProgramDocument) -> NodeId {
    doc.attachment
        .inline_definition()
        .unwrap()
        .graph(doc.main_graph)
        .unwrap()
        .nodes[0]
        .id
}
fn request(
    a: db::AssetId,
    doc: &BlueprintProgramDocument,
    rev: u64,
    p: [f64; 2],
) -> SemanticActionRequest {
    let definition = doc.attachment.inline_definition().unwrap();
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: doc.main_graph,
    };
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: graph_semantic_ref(a.into_raw(), graph),
        operation: "blueprint.nodes_move".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "blueprint.nodes".parse().unwrap(),
                SemanticValue::List(vec![SemanticValue::Reference(Box::new(node_semantic_ref(
                    a.into_raw(),
                    graph,
                    node(doc),
                )))]),
            ),
            (
                "blueprint.positions".parse().unwrap(),
                SemanticValue::List(vec![SemanticValue::List(vec![
                    SemanticValue::Number(p[0]),
                    SemanticValue::Number(p[1]),
                ])]),
            ),
        ]),
        expected_revision: Some(rev),
        dry_run: false,
    }
}
fn open(a: db::AssetId, doc: &BlueprintProgramDocument) -> Arc<dyn ProjectDomainWorkingState> {
    prepared_adapter()
        .open_working_state(a, &encode_program(doc).unwrap())
        .unwrap()
        .unwrap()
}
fn prepare(
    s: &Arc<dyn ProjectDomainWorkingState>,
    a: db::AssetId,
    rev: u64,
    r: &SemanticActionRequest,
) -> ProjectDomainDeltaResult {
    s.prepare_action(a, rev, r).unwrap().unwrap()
}
fn proved(
    s: &Arc<dyn ProjectDomainWorkingState>,
    a: db::AssetId,
    rev: u64,
    r: &SemanticActionRequest,
    p: &ProjectDomainDeltaResult,
) -> bool {
    s.is_noop_action(a, rev, r, p).unwrap_or(false)
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn repeated_exact_present_move_reprepares_without_body_codec() {
    let _guard = WINDOW.lock().unwrap();
    let (a, doc) = starter();
    let baseline = encode_program(&doc).unwrap();
    let state = open(a, &doc);
    let first = request(a, &doc, 0, [96., 48.]);
    let delta = prepare(&state, a, 0, &first);
    let current = state.transition(&delta.delta, false).unwrap();
    let same = request(a, &doc, 1, [96., 48.]);
    assert!(BlueprintProjectAdapter::new().supports_noop_action(&same));
    let capture = BlueprintCodecWorkCapture::start();
    let p = prepare(&current, a, 1, &same);
    assert!(p.diff.changes.is_empty() && p.reverse_diff.changes.is_empty());
    assert!(proved(&current, a, 1, &same, &p));
    let stats = capture.snapshot();
    capture.stop();
    assert_eq!(stats.document_encodes, 0);
    assert_eq!(stats.document_decodes, 0);
    assert_eq!(stats.typed_encode_attempts, 0);
    assert_eq!(stats.typed_decode_attempts, 0);
    assert_eq!(
        state.encode(),
        baseline,
        "historical owning root remains exact"
    );
    let bytes = current.encode();
    let canonical = decode_program(&bytes).unwrap();
    let d = canonical.attachment.inline_definition().unwrap();
    assert_eq!(
        d.graph(canonical.main_graph).unwrap().presentation.nodes[&node(&canonical)].position,
        [96., 48.]
    );
    assert_eq!(encode_program(&canonical).unwrap(), bytes);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn absent_presentation_to_same_coordinates_is_an_authored_change() {
    let _guard = WINDOW.lock().unwrap();
    let (a, mut doc) = starter();
    let n = node(&doc);
    let graph = doc.main_graph;
    graph_mut(&mut doc, graph).presentation.nodes.remove(&n);
    let before = encode_program(&doc).unwrap();
    let state = open(a, &doc);
    let r = request(a, &doc, 0, [0., 0.]);
    let p = prepare(&state, a, 0, &r);
    assert!(!proved(&state, a, 0, &r, &p));
    assert!(p.diff.changes.iter().any(|c|matches!(c,SemanticChange::PropertyChanged{property,..}if property.as_str()=="behavior.node_presentation")));
    let next = state.transition(&p.delta, false).unwrap();
    let bytes = next.encode();
    assert_ne!(bytes, before);
    let parsed = decode_program(&bytes).unwrap();
    assert!(
        parsed
            .attachment
            .inline_definition()
            .unwrap()
            .graph(graph)
            .unwrap()
            .presentation
            .nodes
            .contains_key(&n)
    );
    assert_eq!(next.transition(&p.delta, true).unwrap().encode(), before);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn signed_zero_changes_canonical_image_and_has_complete_inverse_diff() {
    let _guard = WINDOW.lock().unwrap();
    for (old, new) in [(0f32, -0f32), (-0f32, 0f32)] {
        let (a, mut doc) = starter();
        let n = node(&doc);
        let graph = doc.main_graph;
        graph_mut(&mut doc, graph)
            .presentation
            .nodes
            .get_mut(&n)
            .unwrap()
            .position[0] = old;
        let before = encode_program(&doc).unwrap();
        let state = open(a, &doc);
        let r = request(a, &doc, 0, [f64::from(new), 0.]);
        let p = prepare(&state, a, 0, &r);
        assert!(!proved(&state, a, 0, &r, &p));
        for (diff, from, to) in [(&p.diff, old, new), (&p.reverse_diff, new, old)] {
            let coordinates = diff
                .changes
                .iter()
                .filter_map(|c| match c {
                    SemanticChange::PropertyChanged {
                        property,
                        before: Some(SemanticValue::Number(b)),
                        after: Some(SemanticValue::Number(a)),
                        ..
                    } if property.as_str() == "blueprint.position_x" => Some((*b, *a)),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(coordinates.len(), 1);
            assert_eq!(coordinates[0].0.to_bits(), f64::from(from).to_bits());
            assert_eq!(coordinates[0].1.to_bits(), f64::from(to).to_bits());
            let records = diff
                .changes
                .iter()
                .filter_map(|c| match c {
                    SemanticChange::PropertyChanged {
                        property,
                        before: Some(SemanticValue::Text(b)),
                        after: Some(SemanticValue::Text(a)),
                        ..
                    } if property.as_str() == "behavior.node_presentation" => Some((b, a)),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(records.len(), 1);
            assert_ne!(records[0].0, records[0].1);
        }
        let next = state.transition(&p.delta, false).unwrap();
        let bytes = next.encode();
        assert_ne!(bytes, before);
        let parsed = decode_program(&bytes).unwrap();
        assert_eq!(
            parsed
                .attachment
                .inline_definition()
                .unwrap()
                .graph(graph)
                .unwrap()
                .presentation
                .nodes[&n]
                .position[0]
                .to_bits(),
            new.to_bits()
        );
        assert_eq!(encode_program(&parsed).unwrap(), bytes);
        assert_eq!(next.transition(&p.delta, true).unwrap().encode(), before);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn proof_rejects_foreign_stale_dryrun_nonfinite_and_forged_prepared_data() {
    let _guard = WINDOW.lock().unwrap();
    let (a, doc) = starter();
    let state = open(a, &doc);
    let r = request(a, &doc, 0, [0., 0.]);
    let p = prepare(&state, a, 0, &r);
    assert!(proved(&state, a, 0, &r, &p));
    for kind in 0..5 {
        let mut bad = r.clone();
        match kind {
            0 => bad.expected_revision = Some(1),
            1 => bad.dry_run = true,
            2 => {
                let b: db::AssetId = SequenceIdGenerator::new(832_000_000).generate();
                bad.target = request(b, &doc, 0, [0., 0.]).target;
            }
            3 => {
                bad.arguments.insert(
                    "blueprint.positions".parse().unwrap(),
                    SemanticValue::List(vec![SemanticValue::List(vec![
                        SemanticValue::Number(f64::NAN),
                        SemanticValue::Number(0.),
                    ])]),
                );
            }
            _ => {
                bad.arguments.insert(
                    "blueprint.nodes".parse().unwrap(),
                    SemanticValue::List(vec![SemanticValue::Reference(Box::new(r.target.clone()))]),
                );
            }
        }
        assert!(
            !proved(&state, a, 0, &bad, &p),
            "rejected request case{kind}"
        );
    }
    let mut bad = ProjectDomainDeltaResult {
        delta: p.delta.clone(),
        diff: p.diff.clone(),
        reverse_diff: p.reverse_diff.clone(),
    };
    // Numeric Value equality may collapse signed zero; exact proof must not.
    bad.delta["moves"][0]["after"]["position"][0] = serde_json::json!(-0.0);
    assert!(!proved(&state, a, 0, &r, &bad));
    let mut changed_size = ProjectDomainDeltaResult {
        delta: p.delta.clone(),
        diff: p.diff.clone(),
        reverse_diff: p.reverse_diff.clone(),
    };
    changed_size.delta["moves"][0]["after"]["size"][0] = serde_json::json!(999.0);
    assert!(!proved(&state, a, 0, &r, &changed_size));
    let mut foreign = r.clone();
    foreign.arguments.insert(
        "origin.unregistered".parse().unwrap(),
        SemanticValue::Integer(1),
    );
    assert!(!proved(&state, a, 0, &foreign, &p));
    assert!(
        !BlueprintProjectAdapter::new().supports_noop_action(&SemanticActionRequest {
            operation: "blueprint.node_move".parse().unwrap(),
            ..r
        })
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn grouped_graph_is_outside_the_empty_group_proof() {
    let _guard = WINDOW.lock().unwrap();
    let (a, mut doc) = starter();
    let n = node(&doc);
    let graph = doc.main_graph;
    let group: PresentationId = SequenceIdGenerator::new(834_000_000).generate();
    graph_mut(&mut doc, graph).presentation.groups.insert(
        group,
        CollapsedGroup {
            id: group,
            title: "not scalar proof scope".into(),
            members: vec![n],
            parent: None,
            position: [0., 0.],
            size: [300., 180.],
        },
    );
    let state = open(a, &doc);
    let r = request(a, &doc, 0, [0., 0.]);
    let p = prepare(&state, a, 0, &r);
    assert!(!proved(&state, a, 0, &r, &p));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn descriptor_uses_real_canonical_codec_and_does_not_invent_body_ownership() {
    let _guard = WINDOW.lock().unwrap();
    let (a, doc) = starter();
    let adapter = prepared_adapter();
    let d = adapter.persistence_descriptor().unwrap();
    assert_eq!(
        (d.canonical_codec, d.canonical_version),
        ("cell.blueprint_program", 1)
    );
    assert_eq!(d.working_schema, "cell.blueprint.program-working.v1");
    assert_eq!(d.delta_version, 1);
    assert_eq!(
        d.operations,
        &[
            "blueprint.organize",
            "behavior.function_extract",
            "blueprint.node_create",
            "blueprint.input_event_create",
            "blueprint.key_event_create",
            "blueprint.key_event_set_input",
            "blueprint.key_event_set_modifiers",
            "blueprint.library_call_create",
            "blueprint.node_move",
            "blueprint.nodes_move",
            "blueprint.node_delete",
            "blueprint.nodes_delete",
            "blueprint.pin_connect",
            "blueprint.pin_disconnect",
            "blueprint.property_set",
            "blueprint.library_error_mode",
        ]
    );
    assert_eq!(
        (d.max_body_bytes, d.max_delta_bytes, d.max_paired_diff_bytes),
        (32 * 1024 * 1024, 4 * 1024 * 1024, 8 * 1024 * 1024)
    );
    let canonical = encode_program(&doc).unwrap();
    let compact = serde_json::to_vec(&doc).unwrap();
    assert_ne!(compact, canonical);
    let capture = BlueprintCodecWorkCapture::start();
    assert_eq!(
        adapter.canonical_image_bytes(a, &compact).unwrap(),
        canonical
    );
    let stats = capture.snapshot();
    capture.stop();
    assert_eq!(stats.document_decodes, 1);
    assert_eq!(stats.document_encodes, 1);
    let other: db::AssetId = SequenceIdGenerator::new(835_000_000).generate();
    assert_eq!(
        adapter.canonical_image_bytes(other, &compact).unwrap(),
        canonical,
        "owner-free body content can be reused; Core source binding owns Asset authority"
    );
    let mut bad = doc.clone();
    bad.schema_version = 2;
    assert!(
        adapter
            .canonical_image_bytes(a, &serde_json::to_vec(&bad).unwrap())
            .is_err()
    );
    assert!(
        adapter
            .canonical_image_bytes(a, b"{\"schema_id\":\"wrong\"}")
            .is_err()
    );
    assert!(
        BlueprintLibraryProjectAdapter::new()
            .persistence_descriptor()
            .is_none()
    );
}

#[cfg(feature = "memory-first-authoring")]
mod session {
    use super::*;
    use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
    use cell_project::*;
    use std::{
        collections::BTreeSet,
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    };
    // Real exclusive ownership of THIS Memory backend. This is neither a
    // Native filesystem lease nor a boolean permission supplied to Core.
    #[derive(Default)]
    struct MemoryBackend {
        memory: cell_storage::MemoryStorage,
        owner: Mutex<Option<std::sync::Weak<MemoryLease>>>,
    }
    #[derive(Clone, Default)]
    struct MemoryStore(Arc<MemoryBackend>);
    struct MemoryLease {
        project: db::ProjectId,
        backend: Arc<MemoryBackend>,
    }
    impl MemoryLease {
        fn acquire(
            store: &MemoryStore,
            project: db::ProjectId,
        ) -> Result<Arc<Self>, ProjectCommandError> {
            let mut slot = store.0.owner.lock().map_err(|_| {
                ProjectCommandError::new(
                    ProjectErrorCode::OperationFailed,
                    "memory writer slot poisoned",
                )
            })?;
            if slot.as_ref().and_then(std::sync::Weak::upgrade).is_some() {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::OperationFailed,
                    "memory backend writer already held",
                ));
            }
            let lease = Arc::new(Self {
                project,
                backend: store.0.clone(),
            });
            *slot = Some(Arc::downgrade(&lease));
            Ok(lease)
        }
    }
    impl ProjectExclusiveBackendWriter for MemoryLease {
        fn project(&self) -> db::ProjectId {
            self.project
        }
        fn check_exclusive(&self) -> Result<(), ProjectCommandError> {
            let slot = self.backend.owner.lock().map_err(|_| {
                ProjectCommandError::new(
                    ProjectErrorCode::OperationFailed,
                    "memory writer slot poisoned",
                )
            })?;
            let held = slot
                .as_ref()
                .and_then(std::sync::Weak::upgrade)
                .ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::OperationFailed,
                        "memory writer slot released",
                    )
                })?;
            if !std::ptr::eq(Arc::as_ptr(&held), self) || held.project != self.project {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::OperationFailed,
                    "memory writer slot belongs to another owner",
                ));
            }
            Ok(())
        }
    }
    impl Drop for MemoryLease {
        fn drop(&mut self) {
            if let Ok(mut slot) = self.backend.owner.lock() {
                if slot
                    .as_ref()
                    .is_some_and(|held| std::ptr::eq(held.as_ptr(), self))
                {
                    *slot = None;
                }
            }
        }
    }
    impl cell_storage::Storage for MemoryStore {
        fn capabilities(
            &self,
            s: cell_storage::StorageScheme,
        ) -> Result<cell_storage::StorageCapabilities, cell_storage::StorageError> {
            self.0.memory.capabilities(s)
        }
        fn read(
            &self,
            p: &cell_storage::VirtualPath,
            c: &cell_storage::OperationContext,
        ) -> Result<Vec<u8>, cell_storage::StorageError> {
            self.0.memory.read(p, c)
        }
        fn read_range(
            &self,
            p: &cell_storage::VirtualPath,
            r: cell_storage::ByteRange,
            c: &cell_storage::OperationContext,
        ) -> Result<Vec<u8>, cell_storage::StorageError> {
            self.0.memory.read_range(p, r, c)
        }
        fn write_atomic(
            &self,
            p: &cell_storage::VirtualPath,
            b: &[u8],
            c: &cell_storage::OperationContext,
        ) -> Result<(), cell_storage::StorageError> {
            self.0.memory.write_atomic(p, b, c)
        }
        fn apply_batch_atomic(
            &self,
            m: &[cell_storage::StorageMutation],
            c: &cell_storage::OperationContext,
        ) -> Result<(), cell_storage::StorageError> {
            self.0.memory.apply_batch_atomic(m, c)
        }
        fn metadata(
            &self,
            p: &cell_storage::VirtualPath,
        ) -> Result<cell_storage::StorageMetadata, cell_storage::StorageError> {
            self.0.memory.metadata(p)
        }
        fn list(
            &self,
            p: &cell_storage::VirtualPath,
        ) -> Result<Vec<cell_storage::StorageMetadata>, cell_storage::StorageError> {
            self.0.memory.list(p)
        }
        fn copy(
            &self,
            a: &cell_storage::VirtualPath,
            b: &cell_storage::VirtualPath,
            c: &cell_storage::OperationContext,
        ) -> Result<(), cell_storage::StorageError> {
            self.0.memory.copy(a, b, c)
        }
        fn move_path(
            &self,
            a: &cell_storage::VirtualPath,
            b: &cell_storage::VirtualPath,
            c: &cell_storage::OperationContext,
        ) -> Result<(), cell_storage::StorageError> {
            self.0.memory.move_path(a, b, c)
        }
        fn remove(&self, p: &cell_storage::VirtualPath) -> Result<(), cell_storage::StorageError> {
            self.0.memory.remove(p)
        }
        fn flush(&self, s: cell_storage::StorageScheme) -> Result<(), cell_storage::StorageError> {
            self.0.memory.flush(s)
        }
        fn flush_parent(
            &self,
            p: &cell_storage::VirtualPath,
        ) -> Result<(), cell_storage::StorageError> {
            self.0.memory.flush_parent(p)
        }
    }
    #[derive(Default)]
    struct Calls {
        full: AtomicUsize,
        encoded: AtomicUsize,
        transition: AtomicUsize,
        trap: AtomicBool,
    }
    struct State {
        inner: Arc<dyn ProjectDomainWorkingState>,
        calls: Arc<Calls>,
    }
    impl ProjectDomainWorkingState for State {
        fn schema(&self) -> &str {
            self.inner.schema()
        }
        fn as_any(&self) -> Option<&dyn std::any::Any> {
            self.inner.as_any()
        }
        fn component(&self, s: &str) -> Option<&dyn std::any::Any> {
            self.inner.component(s)
        }
        fn encoded_size_upper_bound(&self) -> usize {
            self.inner.encoded_size_upper_bound()
        }
        fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
            self.inner.referenced_assets()
        }
        fn prepare_action(
            &self,
            a: db::AssetId,
            r: u64,
            q: &SemanticActionRequest,
        ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
            self.inner.prepare_action(a, r, q)
        }
        fn is_noop_action(
            &self,
            a: db::AssetId,
            r: u64,
            q: &SemanticActionRequest,
            p: &ProjectDomainDeltaResult,
        ) -> Result<bool, ProjectCommandError> {
            self.inner.is_noop_action(a, r, q, p)
        }
        fn transition(
            &self,
            d: &serde_json::Value,
            rev: bool,
        ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
            self.calls.transition.fetch_add(1, Ordering::SeqCst);
            Ok(Arc::new(Self {
                inner: self.inner.transition(d, rev)?,
                calls: self.calls.clone(),
            }))
        }
        fn encode(&self) -> Vec<u8> {
            assert!(
                !self.calls.trap.load(Ordering::SeqCst),
                "verified no-op must not encode/materialize complete body"
            );
            self.calls.encoded.fetch_add(1, Ordering::SeqCst);
            self.inner.encode()
        }
    }
    struct Adapter {
        inner: BlueprintProjectAdapter,
        calls: Arc<Calls>,
    }
    impl ProjectDomainAdapter for Adapter {
        fn prepare_environment(
            &self,
            budget: &mut dyn ProjectDomainPreparationBudget,
        ) -> Result<(), ProjectCommandError> {
            self.inner.prepare_environment(budget)
        }
        fn domain(&self) -> cell_semantics::SemanticName {
            self.inner.domain()
        }
        fn supports(&self, k: &db::AssetKind) -> bool {
            self.inner.supports(k)
        }
        fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
            self.inner.persistence_descriptor()
        }
        fn canonical_image_bytes(
            &self,
            a: db::AssetId,
            b: &[u8],
        ) -> Result<Vec<u8>, ProjectCommandError> {
            self.calls.full.fetch_add(1, Ordering::SeqCst);
            self.inner.canonical_image_bytes(a, b)
        }
        fn create_document(&self, a: db::AssetId) -> Result<Vec<u8>, ProjectCommandError> {
            self.inner.create_document(a)
        }
        fn working_state_schema(&self) -> Option<&str> {
            self.inner.working_state_schema()
        }
        fn supports_noop_action(&self, q: &SemanticActionRequest) -> bool {
            self.inner.supports_noop_action(q)
        }
        fn validate_persisted_delta(
            &self,
            a: db::AssetId,
            s: &str,
            d: &serde_json::Value,
        ) -> Result<(), ProjectCommandError> {
            self.inner.validate_persisted_delta(a, s, d)
        }
        fn open_working_state(
            &self,
            a: db::AssetId,
            b: &[u8],
        ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
            self.calls.full.fetch_add(1, Ordering::SeqCst);
            self.inner.open_working_state(a, b).map(|v| {
                v.map(|inner| {
                    Arc::new(State {
                        inner,
                        calls: self.calls.clone(),
                    }) as Arc<dyn ProjectDomainWorkingState>
                })
            })
        }
        fn validate_document(&self, b: &[u8]) -> Result<(), ProjectCommandError> {
            self.calls.full.fetch_add(1, Ordering::SeqCst);
            self.inner.validate_document(b)
        }
        fn apply_action(
            &self,
            a: db::AssetId,
            b: &[u8],
            r: u64,
            q: &SemanticActionRequest,
        ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
            self.calls.full.fetch_add(1, Ordering::SeqCst);
            self.inner.apply_action(a, b, r, q)
        }
        fn referenced_assets(
            &self,
            b: &[u8],
        ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
            self.inner.referenced_assets(b)
        }
        fn operation_schema(&self) -> Result<ProjectDomainSchema, ProjectCommandError> {
            self.inner.operation_schema()
        }
        fn validates_relations(&self) -> bool {
            self.inner.validates_relations()
        }
        fn validate_relations(
            &self,
            a: db::AssetId,
            b: &[u8],
            s: &ProjectDomainDescriptors,
        ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
            self.calls.full.fetch_add(1, Ordering::SeqCst);
            self.inner.validate_relations(a, b, s)
        }
        fn query_snapshot_with_project(
            &self,
            p: db::ProjectId,
            a: db::AssetId,
            b: &[u8],
            r: u64,
        ) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError> {
            self.calls.full.fetch_add(1, Ordering::SeqCst);
            self.inner.query_snapshot_with_project(p, a, b, r)
        }
    }
    async fn actual_session_noop() {
        let _guard = WINDOW.lock().unwrap();
        let (a, doc) = starter();
        let baseline = encode_program(&doc).unwrap();
        let mut ids = SequenceIdGenerator::new(836_000_000);
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = db::ResourceCatalog::new(ids.generate(), "Real BP no-op");
        let scope = db::project_scope(&catalog).unwrap();
        for cap in [
            "project.view",
            "asset.view",
            "project.domain.edit",
            "project.domain.commit",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    cap.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let settings = db::ProjectSettings {
            name: "Real BP no-op".into(),
            author: String::new(),
            description: String::new(),
            version: String::new(),
            icon: "cube".into(),
            raytracing_enabled: false,
            main: None,
        };
        catalog.project_metadata = Some(settings.metadata());
        let now = chrono::Utc::now();
        let saved_revision = ids.generate();
        catalog.revisions.insert(
            saved_revision,
            db::AssetRevision {
                id: saved_revision,
                asset_id: a,
                parent: None,
                author: principal.principal(),
                created_at: now,
                message: "trusted initial canonical BP".into(),
                blobs: vec![db::BlobReference {
                    role: "content".into(),
                    blob: db::BlobId::for_bytes(&baseline),
                    len: baseline.len() as u64,
                }],
            },
        );
        catalog.assets.insert(
            a,
            db::AssetRecord {
                id: a,
                kind: db::AssetKind::Blueprint,
                path: db::AssetPath::new("Noop.bp").unwrap(),
                display_name: "Real BP".into(),
                tags: BTreeSet::new(),
                current_revision: Some(saved_revision),
                created_at: now,
                updated_at: now,
            },
        );
        let mut initial = ProjectResourceState::new(catalog, Default::default()).unwrap();
        initial.working_copies.insert(
            a,
            ProjectWorkingCopy {
                domain: "cell.blueprint".into(),
                revision: 0,
                bytes: baseline.clone().into(),
                dirty: false,
            },
        );
        let calls = Arc::new(Calls::default());
        let domains: Vec<Arc<dyn ProjectDomainAdapter>> = vec![Arc::new(Adapter {
            inner: BlueprintProjectAdapter::new(),
            calls: calls.clone(),
        })];
        let store = MemoryStore::default();
        let project = initial.catalog.project_id;
        let lease = MemoryLease::acquire(&store, project).unwrap();
        lease.check_exclusive().unwrap();
        assert!(
            MemoryLease::acquire(&store, project).is_err(),
            "actual backend slot rejects a second writer"
        );
        let weak_lease = Arc::downgrade(&lease);
        let guard = ProjectReferenceWriterGuard::backend(lease.clone());
        drop(lease);
        assert!(
            weak_lease.upgrade().is_some(),
            "guard must strongly own the acquired lease"
        );
        let mut session = ProjectResourceSession::create_with_domains(
            store.clone(),
            initial,
            settings,
            SequenceIdGenerator::new(837_000_000),
            Default::default(),
            domains,
            principal.clone(),
            guard.clone(),
        )
        .await
        .unwrap();
        drop(guard);
        assert!(
            MemoryLease::acquire(&store, project).is_err(),
            "live Session retains exclusive backend ownership"
        );
        ids = SequenceIdGenerator::new(838_000_000);
        let mutation = ProjectSessionEditRequest {
            expected: session.edit_cursor(),
            command: ProjectCommandRequest {
                command_id: ids.generate(),
                expected_revision: session.revision(),
                principal: principal.clone(),
                label: "actual move".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::ApplySemanticAction {
                    asset: a,
                    request: request(a, &doc, 0, [96., 48.]),
                },
            },
        };
        let applied = session.accept_in_session(&mutation).await;
        assert_eq!(
            applied.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            applied.diagnostics
        );
        let before = session.state().working_copies[&a].clone();
        let cursor = session.edit_cursor();
        let history = session.history_state();
        let counts = (
            calls.full.load(Ordering::SeqCst),
            calls.encoded.load(Ordering::SeqCst),
            calls.transition.load(Ordering::SeqCst),
        );
        calls.trap.store(true, Ordering::SeqCst);
        let capture = BlueprintCodecWorkCapture::start();
        let same = ProjectSessionEditRequest {
            expected: cursor,
            command: ProjectCommandRequest {
                command_id: ids.generate(),
                expected_revision: session.revision(),
                principal: principal.clone(),
                label: "verified exact move".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::ApplySemanticAction {
                    asset: a,
                    request: request(a, &doc, before.revision, [96., 48.]),
                },
            },
        };
        let noop = session.accept_in_session(&same).await;
        assert_eq!(
            noop.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            noop.diagnostics
        );
        assert_eq!((noop.from, noop.to), (cursor, cursor));
        assert!(noop.changes.is_empty());
        assert_eq!(session.history_state(), history);
        let after = &session.state().working_copies[&a];
        assert_eq!(after.revision, before.revision);
        assert_eq!(after.bytes.root_identity(), before.bytes.root_identity());
        assert!(after.bytes.ptr_eq(&before.bytes));
        // Actual current-policy rejection remains in Core, even for proven values.
        let mut denied = same.clone();
        denied.command.command_id = ids.generate();
        denied.command.principal = PrincipalContext::new(ids.generate());
        assert_ne!(
            session.accept_in_session(&denied).await.status,
            ProjectSessionEditStatus::AcceptedInSession
        );
        assert_eq!(session.edit_cursor(), cursor);
        assert_eq!(session.history_state(), history);
        let stats = capture.snapshot();
        capture.stop();
        calls.trap.store(false, Ordering::SeqCst);
        assert_eq!(stats.document_encodes, 0);
        assert_eq!(stats.typed_encode_attempts, 0);
        assert_eq!(
            (
                calls.full.load(Ordering::SeqCst),
                calls.encoded.load(Ordering::SeqCst),
                calls.transition.load(Ordering::SeqCst)
            ),
            counts
        );
        // Undo once returns the actual old author image: no hidden no-op leaf.
        let undo = ProjectSessionEditRequest {
            expected: cursor,
            command: ProjectCommandRequest {
                command_id: ids.generate(),
                expected_revision: session.revision(),
                principal,
                label: "undo real move".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::Undo,
            },
        };
        assert_eq!(
            session.accept_in_session(&undo).await.status,
            ProjectSessionEditStatus::AcceptedInSession
        );
        assert_eq!(
            session.state().working_copies[&a]
                .bytes
                .materialize(32 * 1024 * 1024)
                .unwrap(),
            baseline
        );
        assert_eq!(
            decode_program(before.bytes.materialize(32 * 1024 * 1024).unwrap())
                .unwrap()
                .attachment
                .inline_definition()
                .unwrap()
                .graph(doc.main_graph)
                .unwrap()
                .presentation
                .nodes[&node(&doc)]
                .position,
            [96., 48.],
            "historical changed root retained"
        );
        let before_zero = session.state().working_copies[&a].clone();
        let from = session.edit_cursor();
        let zero = ProjectSessionEditRequest {
            expected: from,
            command: ProjectCommandRequest {
                command_id: ids.generate(),
                expected_revision: session.revision(),
                principal: undo.command.principal.clone(),
                label: "actual signed-zero author move".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::ApplySemanticAction {
                    asset: a,
                    request: request(a, &doc, before_zero.revision, [-0.0, 0.0]),
                },
            },
        };
        let changed = session.accept_in_session(&zero).await;
        assert_eq!(
            changed.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            changed.diagnostics
        );
        assert_eq!(
            changed.to.seq,
            changed.from.seq + 1,
            "wire-sensitive movement is an actual producer, never no-op"
        );
        assert!(changed.changes.iter().any(|c| matches!(c, ProjectChange::Semantic { diff, .. } if diff.changes.iter().any(|d| matches!(d, SemanticChange::PropertyChanged { property, .. } if property.as_str() == "behavior.node_presentation")))));
        let after_zero = &session.state().working_copies[&a];
        assert_ne!(
            after_zero.bytes.root_identity(),
            before_zero.bytes.root_identity()
        );
        let canonical =
            decode_program(after_zero.bytes.materialize(32 * 1024 * 1024).unwrap()).unwrap();
        assert_eq!(
            canonical
                .attachment
                .inline_definition()
                .unwrap()
                .graph(doc.main_graph)
                .unwrap()
                .presentation
                .nodes[&node(&doc)]
                .position[0]
                .to_bits(),
            (-0f32).to_bits()
        );
        drop(session);
        assert!(
            weak_lease.upgrade().is_none(),
            "successful Session teardown releases its final guard"
        );
        assert!(
            store.0.owner.lock().unwrap().is_none(),
            "RAII clears the actual backend writer slot"
        );
        let replacement = MemoryLease::acquire(&store, project).unwrap();
        replacement.check_exclusive().unwrap();
        drop(replacement);
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn actual_session_exact_noop_keeps_cursor_history_image_and_encoder_trap() {
        pollster::block_on(actual_session_noop());
    }
    #[cfg(target_arch = "wasm32")]
    #[wasm_bindgen_test::wasm_bindgen_test(async)]
    async fn actual_session_exact_noop_keeps_cursor_history_image_and_encoder_trap() {
        actual_session_noop().await;
    }
}

fn planned_move_request(
    a: db::AssetId,
    graph: GraphTarget,
    view: &BlueprintEditor,
    revision: u64,
    kind: BlueprintEditKind,
) -> (SemanticActionRequest, &'static str) {
    let plan = author_commands::BlueprintAuthorPlan::from_kind_for_graph(a, graph, view, kind)
        .unwrap()
        .unwrap();
    (
        SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target: plan.target,
            operation: plan.operation.parse().unwrap(),
            arguments: plan.arguments,
            expected_revision: Some(revision),
            dry_run: false,
        },
        plan.label,
    )
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn single_move_lowering_matches_batch_one_and_prepares_before_from_the_real_author_root() {
    let _guard = WINDOW.lock().unwrap();
    let (a, mut doc) = starter();
    let n = node(&doc);
    let main = doc.main_graph;
    graph_mut(&mut doc, main)
        .presentation
        .nodes
        .get_mut(&n)
        .unwrap()
        .position = [12., 7.];
    let baseline = encode_program(&doc).unwrap();
    let state = open(a, &doc);
    let (graph, mut view) = BlueprintProjectAdapter::new()
        .decode_graph(&baseline, None)
        .unwrap();
    // The view is NOT the before-image authority. Same IDs but intentionally
    // stale display geometry must not leak into the author delta's before.
    view.nodes
        .iter_mut()
        .find(|node| node.id == n)
        .unwrap()
        .position = math::Vec2::new(9000., 9000.);
    let position = math::Vec2::new(96., 48.);
    let (single, label) = planned_move_request(
        a,
        graph,
        &view,
        0,
        BlueprintEditKind::Move { node: n, position },
    );
    let (batch, batch_label) = planned_move_request(
        a,
        graph,
        &view,
        0,
        BlueprintEditKind::MoveMany {
            positions: vec![(n, position)],
        },
    );
    assert_eq!(label, "移动蓝图节点");
    assert_eq!(batch_label, "移动蓝图选择");
    assert_eq!(single.operation.as_str(), "blueprint.nodes_move");
    assert_eq!(single.target, graph_semantic_ref(a.into_raw(), graph));
    let nodes_key: cell_semantics::SemanticName = "blueprint.nodes".parse().unwrap();
    assert_eq!(
        single.arguments[&nodes_key],
        SemanticValue::List(vec![SemanticValue::Reference(Box::new(node_semantic_ref(
            a.into_raw(),
            graph,
            n
        )))])
    );
    assert_eq!(single.target, batch.target);
    assert_eq!(single.arguments, batch.arguments);
    assert!(
        BlueprintProjectAdapter::new()
            .persistence_descriptor()
            .unwrap()
            .operations
            .contains(&single.operation.as_str())
    );
    let p = prepare(&state, a, 0, &single);
    let q = prepare(&state, a, 0, &batch);
    assert_eq!(p.delta, q.delta);
    assert_eq!(p.diff, q.diff);
    assert_eq!(p.reverse_diff, q.reverse_diff);
    assert_eq!(
        p.delta["moves"][0]["before"]["position"],
        serde_json::json!([12., 7.])
    );
    assert!(!p.diff.changes.is_empty());
    assert!(!proved(&state, a, 0, &single, &p));
    let current = state.transition(&p.delta, false).unwrap();
    assert_eq!(
        current.encode(),
        state.transition(&q.delta, false).unwrap().encode()
    );
    assert_eq!(
        current.transition(&p.delta, true).unwrap().encode(),
        baseline
    );
    assert_eq!(
        state.encode(),
        baseline,
        "retained author root stays unchanged"
    );
    let current_before_noop = current.encode();
    let capture = BlueprintCodecWorkCapture::start();
    let (repeat, _) = planned_move_request(
        a,
        graph,
        &view,
        1,
        BlueprintEditKind::Move { node: n, position },
    );
    let unchanged = prepare(&current, a, 1, &repeat);
    assert!(unchanged.diff.changes.is_empty() && unchanged.reverse_diff.changes.is_empty());
    assert!(proved(&current, a, 1, &repeat, &unchanged));
    let stats = capture.snapshot();
    capture.stop();
    assert_eq!(stats.document_encodes, 0);
    assert_eq!(stats.document_decodes, 0);
    assert_eq!(stats.typed_encode_attempts, 0);
    assert_eq!(stats.typed_decode_attempts, 0);
    assert_eq!(current.encode(), current_before_noop);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn normalized_single_move_keeps_full_owner_graph_node_and_revision_rejections() {
    let _guard = WINDOW.lock().unwrap();
    let (a, doc) = starter();
    let baseline = encode_program(&doc).unwrap();
    let state = open(a, &doc);
    let (graph, view) = BlueprintProjectAdapter::new()
        .decode_graph(&baseline, None)
        .unwrap();
    let n = node(&doc);
    let position = math::Vec2::new(36., 18.);
    let (valid, _) = planned_move_request(
        a,
        graph,
        &view,
        0,
        BlueprintEditKind::Move { node: n, position },
    );
    let mut stale = valid.clone();
    stale.expected_revision = Some(1);
    assert_eq!(
        state.prepare_action(a, 0, &stale).err().unwrap().code,
        cell_project::ProjectErrorCode::RevisionConflict
    );
    let foreign_asset: db::AssetId = SequenceIdGenerator::new(853_000_000).generate();
    let (foreign, _) = planned_move_request(
        foreign_asset,
        graph,
        &view,
        0,
        BlueprintEditKind::Move { node: n, position },
    );
    assert!(state.prepare_action(a, 0, &foreign).is_err());
    let GraphTarget::Definition {
        definition,
        graph: actual_graph,
    } = graph;
    for other in [
        GraphTarget::Definition {
            definition: SequenceIdGenerator::new(854_000_000).generate(),
            graph: actual_graph,
        },
        GraphTarget::Definition {
            definition,
            graph: SequenceIdGenerator::new(855_000_000).generate(),
        },
    ] {
        let (foreign, _) = planned_move_request(
            a,
            other,
            &view,
            0,
            BlueprintEditKind::Move { node: n, position },
        );
        assert!(state.prepare_action(a, 0, &foreign).is_err());
    }
    let foreign_node: NodeId = SequenceIdGenerator::new(856_000_000).generate();
    let (foreign, _) = planned_move_request(
        a,
        graph,
        &view,
        0,
        BlueprintEditKind::Move {
            node: foreign_node,
            position,
        },
    );
    assert!(state.prepare_action(a, 0, &foreign).is_err());
    for position in [
        math::Vec2::new(f32::NAN, 0.),
        math::Vec2::new(0., f32::INFINITY),
        math::Vec2::new(10_000_001., 0.),
    ] {
        assert!(
            author_commands::BlueprintAuthorPlan::from_kind_for_graph(
                a,
                graph,
                &view,
                BlueprintEditKind::Move { node: n, position }
            )
            .is_err()
        );
    }
    assert_eq!(
        state.encode(),
        baseline,
        "failed planning/prepare never changes the author root"
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn normalized_single_move_preserves_signed_zero_wire_change_and_inverse() {
    let _guard = WINDOW.lock().unwrap();
    for (before, after) in [(0f32, -0f32), (-0f32, 0f32)] {
        let (a, mut doc) = starter();
        let n = node(&doc);
        let main = doc.main_graph;
        graph_mut(&mut doc, main)
            .presentation
            .nodes
            .get_mut(&n)
            .unwrap()
            .position[0] = before;
        let baseline = encode_program(&doc).unwrap();
        let state = open(a, &doc);
        let (graph, view) = BlueprintProjectAdapter::new()
            .decode_graph(&baseline, None)
            .unwrap();
        let (r, _) = planned_move_request(
            a,
            graph,
            &view,
            0,
            BlueprintEditKind::Move {
                node: n,
                position: math::Vec2::new(after, 0.),
            },
        );
        let positions_key: cell_semantics::SemanticName = "blueprint.positions".parse().unwrap();
        let SemanticValue::List(points) = &r.arguments[&positions_key] else {
            panic!("position batch")
        };
        let SemanticValue::List(point) = &points[0] else {
            panic!("position pair")
        };
        let SemanticValue::Number(x) = &point[0] else {
            panic!("numeric x")
        };
        assert_eq!(x.to_bits(), f64::from(after).to_bits());
        let p = prepare(&state, a, 0, &r);
        assert!(!proved(&state, a, 0, &r, &p));
        assert!(p.diff.changes.iter().any(|c|matches!(c,SemanticChange::PropertyChanged {property,..} if property.as_str()=="behavior.node_presentation")));
        assert!(p.reverse_diff.changes.iter().any(|c|matches!(c,SemanticChange::PropertyChanged {property,..} if property.as_str()=="behavior.node_presentation")));
        let next = state.transition(&p.delta, false).unwrap();
        let bytes = next.encode();
        assert_ne!(bytes, baseline);
        let parsed = decode_program(&bytes).unwrap();
        assert_eq!(
            parsed
                .attachment
                .inline_definition()
                .unwrap()
                .graph(main)
                .unwrap()
                .presentation
                .nodes[&n]
                .position[0]
                .to_bits(),
            after.to_bits()
        );
        assert_eq!(next.transition(&p.delta, true).unwrap().encode(), baseline);
        assert_eq!(state.encode(), baseline);
    }
}
