//! G4 real external SDK deletion through the formal Provider and Project Command.
#![cfg(feature = "memory-first-authoring")]
use blueprint_editor::{function_library::*, *};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticValue};
use cell_storage::OperationContext;
use std::{collections::BTreeMap, sync::Arc};
#[path = "support/pin_shape_sdk.rs"]
mod sdk_source;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
const PROFILE: &str = "qa.g4.sdk-delete-command.v1";
const LIMIT: usize = 32 << 20;
#[derive(Default)]
struct Oracle {
    work: u64,
    stage: u64,
    resident: u64,
}
impl ProjectDomainPreparationBudget for Oracle {
    fn reserve(&mut self, w: u64, s: u64, r: u64) -> Result<(), ProjectCommandError> {
        self.work = self.work.checked_add(w).ok_or_else(|| {
            ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, "SDK oracle work overflow")
        })?;
        self.stage = self.stage.checked_add(s).ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "SDK oracle stage overflow",
            )
        })?;
        self.resident = self.resident.checked_add(r).ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "SDK oracle resident overflow",
            )
        })?;
        if self.work > 256 << 20 || self.stage > 64 << 20 || self.resident > 64 << 20 {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "SDK fixture oracle cap",
            ));
        }
        Ok(())
    }
}
struct Seed;
impl ProjectCreationTemplate for Seed {
    fn profile_id(&self) -> &'static str {
        PROFILE
    }
    fn asset_specs(&self) -> Vec<ProjectTemplateAsset> {
        vec![ProjectTemplateAsset {
            kind: db::AssetKind::Blueprint,
            path: db::AssetPath::new("Main.bp").unwrap(),
            display_name: "SDK capture caller".into(),
        }]
    }
    fn domain_adapters(&self) -> Vec<Arc<dyn ProjectDomainAdapter>> {
        vec![Arc::new(BlueprintProjectAdapter::new())]
    }
    fn create_document(
        &self,
        index: usize,
        asset: db::AssetId,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        assert_eq!(index, 0);
        let adapter = BlueprintProjectAdapter::new();
        adapter.prepare_environment(&mut Oracle::default())?;
        let mut doc = decode_program(&adapter.create_document(asset)?)?;
        let graph = doc.main_graph;
        let lib = sdk_source::registered();
        let entry = LibraryCatalogEntry {
            library: Arc::new(lib.spec().clone()),
            reference: lib.exact_ref("bounded").unwrap(),
            package_source: None,
        };
        create_call(
            doc.attachment.inline_definition_mut().unwrap(),
            graph,
            entry,
            [200., 40.],
        )?;
        encode_program(&doc)
    }
}
async fn author(s: &ProjectSessionHandle, asset: db::AssetId) -> ProjectAuthorDocument {
    s.read_author_document(
        ProjectAuthorDocumentRequest {
            project: s.manifest().project_id,
            asset,
            expected_project_revision: s.current_project_revision().unwrap(),
            max_bytes: LIMIT as u64,
        },
        OperationContext::default(),
    )
    .await
    .unwrap()
}
fn bytes(a: &ProjectAuthorDocument) -> Vec<u8> {
    a.document.bytes.materialize(LIMIT).unwrap().to_vec()
}
fn call(doc: &BlueprintProgramDocument) -> &NodeData {
    doc.attachment
        .inline_definition()
        .unwrap()
        .graph(doc.main_graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::LibraryCall)
        .unwrap()
}
async fn command(s: &ProjectSessionHandle, c: ProjectCommand) -> ProjectSessionEditResult {
    let r = s
        .accept_session_edit(
            SystemIdGenerator.generate(),
            c,
            "SDK local delete formal Command".into(),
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
    r
}
fn identity_inventory(
    session: &ProjectSessionHandle,
    asset: db::AssetId,
    author: &ProjectAuthorDocument,
) -> serde_json::Value {
    let raw = bytes(author);
    // Complete author reads return byte projections. Borrow their actual
    // Core-owned typed root through the original qualified lease instead.
    let lease = session
        .session_author_root_lease(
            session.manifest().project_id,
            asset,
            author.project_revision,
            session.edit_cursor().unwrap(),
            LIMIT as u64,
        )
        .unwrap();
    assert_eq!(lease.author_revision(), author.document.revision);
    assert_eq!(lease.materialize(session.as_ref(), LIMIT).unwrap(), raw);
    let component = lease
        .read_component(
            session.as_ref(),
            BlueprintProjectAdapter::new()
                .working_state_schema()
                .unwrap(),
        )
        .unwrap()
        .expect("actual current Blueprint component");
    let root = working_definition_from_component(component)
        .expect("actual current Blueprint Working root");
    let graphs = root
        .graph_targets()
        .map(|target| {
            let graph = root.graph(target).unwrap();
            serde_json::json!({"target":target,
                "live_order":graph.nodes().map(|node|node.id).collect::<Vec<_>>(),
                "known_records":graph.known_node_records().collect::<Vec<_>>()})
        })
        .collect::<Vec<_>>();
    serde_json::json!({"graphs":graphs,
            "known_nodes":root.known_node_identities().unwrap().collect::<Vec<_>>(),
            "known_pins":root.known_pin_identities().unwrap().collect::<Vec<_>>(),
            "known_handlers":root.known_handler_records().collect::<Vec<_>>(),
            "accepted_insert_proofs":root.accepted_insert_proofs().unwrap().collect::<Vec<_>>()})
}
async fn case() {
    #[cfg(not(target_arch = "wasm32"))]
    let (directory, p, locator) = {
        let directory = std::path::PathBuf::from(
            "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1-g4-20261102/qa/sdk-command",
        )
        .join(SystemIdGenerator.generate::<db::ProjectId>().to_string());
        std::fs::create_dir_all(&directory).unwrap();
        let p: ProjectStoreProviderHandle = Arc::new(
            DesktopProjectStoreProvider::with_user_state_root(directory.join("user-state")),
        );
        let locator = Some(ProjectLocator::DesktopPath(directory.join("sdk.cell")));
        (directory, p, locator)
    };
    #[cfg(target_arch = "wasm32")]
    let (p, locator) = {
        let p: ProjectStoreProviderHandle =
            std::rc::Rc::new(WebProjectStoreProvider::open().await.unwrap());
        (p, None)
    };
    p.register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
        .unwrap();
    p.register_creation_template(Arc::new(Seed)).unwrap();
    let s = ProjectLifecycleCommands::trusted_local(p.as_ref())
        .execute(ProjectLifecycleRequest::create_with_profile(
            ProjectCreateRequest {
                name: format!(
                    "G4 SDK delete {}",
                    SystemIdGenerator.generate::<db::ProjectId>()
                ),
                locator,
            },
            PROFILE.into(),
        ))
        .await
        .into_session()
        .unwrap();
    let asset = *s.current_catalog().unwrap().assets.keys().next().unwrap();
    let project = s.manifest().project_id;
    let initial = author(&s, asset).await;
    let before = bytes(&initial);
    let doc = decode_program(&before).unwrap();
    let node = call(&doc).clone();
    let imports = doc
        .attachment
        .inline_definition()
        .unwrap()
        .library_imports
        .clone();
    let target = GraphTarget::Definition {
        definition: doc.attachment.inline_definition().unwrap().id,
        graph: doc.main_graph,
    };
    let request = SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target: node_semantic_ref(asset.into_raw(), target, node.id),
        operation: "blueprint.node_delete".parse().unwrap(),
        arguments: BTreeMap::new(),
        expected_revision: Some(initial.document.revision),
        dry_run: false,
    };
    let history = s.history_state().unwrap();
    let from = s.edit_cursor().unwrap();
    let result = command(&s, ProjectCommand::ApplySemanticAction { asset, request }).await;
    assert_eq!(result.to.seq, from.seq + 1);
    assert_eq!(result.history.undo_len, history.undo_len + 1);
    let removed = bytes(&author(&s, asset).await);
    let removed_doc = decode_program(&removed).unwrap();
    assert!(
        !removed_doc
            .attachment
            .inline_definition()
            .unwrap()
            .graph(doc.main_graph)
            .unwrap()
            .nodes
            .iter()
            .any(|n| n.id == node.id)
    );
    assert_eq!(
        removed_doc
            .attachment
            .inline_definition()
            .unwrap()
            .library_imports,
        imports
    );
    command(&s, ProjectCommand::Undo).await;
    assert_eq!(bytes(&author(&s, asset).await), before);
    command(&s, ProjectCommand::Redo).await;
    assert_eq!(bytes(&author(&s, asset).await), removed);
    let at = s.edit_cursor().unwrap();
    let saved = s
        .save_all_session_edits(
            SystemIdGenerator.generate(),
            "G4 SDK save".into(),
            s.current_project_revision().unwrap(),
            at,
        )
        .await
        .unwrap();
    assert_eq!(
        saved.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        saved.command.diagnostics
    );
    assert_eq!(saved.saved_through, at);
    s.flush_session_recovery().await.unwrap();
    let inventory = identity_inventory(&s, asset, &author(&s, asset).await);
    assert!(
        inventory["known_nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row[0] == serde_json::json!(node.id) && row[2] == false)
    );
    let final_cursor = s.edit_cursor().unwrap();
    let final_history = s.history_state().unwrap();
    drop(initial);
    drop(s);
    drop(p);
    #[cfg(not(target_arch = "wasm32"))]
    let (cold, locator) = {
        let p: ProjectStoreProviderHandle = Arc::new(
            DesktopProjectStoreProvider::with_user_state_root(directory.join("cold-state")),
        );
        (p, ProjectLocator::DesktopPath(directory.join("sdk.cell")))
    };
    #[cfg(target_arch = "wasm32")]
    let (cold, locator) = {
        let p: ProjectStoreProviderHandle =
            std::rc::Rc::new(WebProjectStoreProvider::open().await.unwrap());
        (p, ProjectLocator::BrowserProject(project))
    };
    cold.register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
        .unwrap();
    let reopened = cold
        .open_project(locator, ProjectAccessMode::Writable)
        .await
        .unwrap();
    let restored = author(&reopened, asset).await;
    assert_eq!(bytes(&restored), removed);
    assert_eq!(identity_inventory(&reopened, asset, &restored), inventory);
    assert_eq!(reopened.edit_cursor().unwrap(), final_cursor);
    assert_eq!(reopened.history_state().unwrap(), final_history);
    assert_eq!(
        decode_program(&bytes(&author(&reopened, asset).await))
            .unwrap()
            .attachment
            .inline_definition()
            .unwrap()
            .library_imports,
        imports
    );
    command(&reopened, ProjectCommand::Undo).await; // explicit Save checkpoint
    command(&reopened, ProjectCommand::Undo).await; // original Redo of node deletion
    assert_eq!(bytes(&author(&reopened, asset).await), before);
    println!(
        "G4_REAL_SDK_DELETE_COMMAND project={project} from={} to={} package_imports_retained={} provider_reopened=true new_os_process=false",
        from.seq,
        final_cursor.seq,
        imports.len()
    );
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn real_sdk_local_delete_formal_command_save_and_provider_reopen() {
    pollster::block_on(case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn real_sdk_local_delete_formal_command_save_and_provider_reopen() {
    case().await;
}

/// Native-only bounded current-format cold acceptance. The graph is explicitly
/// seeded at creation; seven deletions themselves use the formal Command path.
#[cfg(not(target_arch = "wasm32"))]
mod new_process {
    use super::*;
    use std::{
        path::{Path, PathBuf},
        time::{Duration, Instant},
    };
    const TASK: &str = "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1-g4-20261102/r5";
    const COLD_PROFILE: &str = "qa.g4.sdk-delete-seven-cold.v1";
    struct ColdSeed(usize);
    impl ProjectCreationTemplate for ColdSeed {
        fn profile_id(&self) -> &'static str {
            COLD_PROFILE
        }
        fn asset_specs(&self) -> Vec<ProjectTemplateAsset> {
            Seed.asset_specs()
        }
        fn domain_adapters(&self) -> Vec<Arc<dyn ProjectDomainAdapter>> {
            Seed.domain_adapters()
        }
        fn create_document(
            &self,
            index: usize,
            asset: db::AssetId,
        ) -> Result<Vec<u8>, ProjectCommandError> {
            assert_eq!(index, 0);
            assert!((9..=700).contains(&self.0));
            let adapter = BlueprintProjectAdapter::new();
            adapter.prepare_environment(&mut Oracle::default())?;
            let mut document = decode_program(&adapter.create_document(asset)?)?;
            let graph = document.main_graph;
            let library = sdk_source::registered();
            for ordinal in 1..self.0 {
                create_call(
                    document.attachment.inline_definition_mut().unwrap(),
                    graph,
                    LibraryCatalogEntry {
                        library: Arc::new(library.spec().clone()),
                        reference: library.exact_ref("bounded").unwrap(),
                        package_source: None,
                    },
                    [ordinal as f32 * 25., 40.],
                )?;
            }
            encode_program(&document)
        }
    }
    fn write_json(path: &Path, value: &serde_json::Value) {
        std::fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
    }
    fn read_json(path: &Path) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }
    fn provider(directory: &Path, state: &str) -> ProjectStoreProviderHandle {
        let provider: ProjectStoreProviderHandle = Arc::new(
            DesktopProjectStoreProvider::with_user_state_root(directory.join(state)),
        );
        provider
            .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
            .unwrap();
        provider
    }
    /// Explicit test oracle, outside any measured local edit. It includes the
    /// full semantic snapshot, canonical author order and derived identity roots.
    fn proof(
        session: &ProjectSessionHandle,
        asset: db::AssetId,
        author: &ProjectAuthorDocument,
    ) -> serde_json::Value {
        let raw = bytes(author);
        let adapter = BlueprintProjectAdapter::new();
        adapter.prepare_environment(&mut Oracle::default()).unwrap();
        let snapshot = adapter
            .author_snapshot(asset, &raw, author.document.revision)
            .unwrap();
        assert!(snapshot.scope.is_none() && snapshot.next_cursor.is_none());
        let mut value = identity_inventory(session, asset, author);
        value["snapshot"] = serde_json::to_value(snapshot).unwrap();
        assert!(serde_json::to_vec(&value).unwrap().len() <= LIMIT);
        value
    }
    async fn save(s: &ProjectSessionHandle) {
        let cursor = s.edit_cursor().unwrap();
        let result = s
            .save_all_session_edits(
                SystemIdGenerator.generate(),
                "G4 seven-delta exact Saved".into(),
                s.current_project_revision().unwrap(),
                cursor,
            )
            .await
            .unwrap();
        assert_eq!(
            result.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.command.diagnostics
        );
        assert_eq!(result.saved_through, cursor);
        assert_eq!(
            s.flush_session_recovery().await.unwrap(),
            s.edit_cursor().unwrap().seq
        );
        assert!(
            s.session_is_fully_published(s.manifest().project_id, s.edit_cursor().unwrap())
                .unwrap()
        );
    }
    async fn saved_bytes(s: &ProjectSessionHandle, asset: db::AssetId) -> Vec<u8> {
        s.read_saved_author_document(
            ProjectSavedAuthorDocumentRequest {
                project: s.manifest().project_id,
                asset,
                revision: s.current_catalog().unwrap().assets[&asset]
                    .current_revision
                    .unwrap(),
                expected_project_revision: s.current_project_revision().unwrap(),
                max_bytes: LIMIT as u64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap()
        .bytes
    }
    async fn parent(directory: &Path, nodes: usize) {
        let p = provider(directory, "parent-state");
        p.register_creation_template(Arc::new(ColdSeed(nodes)))
            .unwrap();
        let s = ProjectLifecycleCommands::trusted_local(p.as_ref())
            .execute(ProjectLifecycleRequest::create_with_profile(
                ProjectCreateRequest {
                    name: format!("G4 seeded {nodes} seven-delta cold"),
                    locator: Some(ProjectLocator::DesktopPath(directory.join("seven.cell"))),
                },
                COLD_PROFILE.into(),
            ))
            .await
            .into_session()
            .unwrap();
        let asset = *s.current_catalog().unwrap().assets.keys().next().unwrap();
        let initial = author(&s, asset).await;
        let before = bytes(&initial);
        let document = decode_program(&before).unwrap();
        let definition = document.attachment.inline_definition().unwrap();
        let graph = definition.graph(document.main_graph).unwrap();
        assert_eq!(graph.nodes.len(), nodes);
        let selected = graph
            .nodes
            .iter()
            .filter(|node| node.template == NodeTemplate::LibraryCall)
            .take(6)
            .map(|node| node.id)
            .chain(std::iter::once(definition.handlers[0].entry))
            .collect::<Vec<_>>();
        assert_eq!(selected.len(), 7);
        let target = GraphTarget::Definition {
            definition: definition.id,
            graph: document.main_graph,
        };
        std::fs::write(directory.join("before.bp"), &before).unwrap();
        write_json(
            &directory.join("before-proof.json"),
            // The first-command baseline is an authorized complete byte view.
            // It does not expose typed inventory; do not fabricate a new root.
            &serde_json::json!({"source":"complete_author_byte_baseline_before_first_command",
                "author_revision":initial.document.revision,"canonical_bytes":before.len(),
                "canonical_digest":db::BlobId::for_bytes(&before),"known_roots":null}),
        );
        let from = s.edit_cursor().unwrap();
        let history = s.history_state().unwrap();
        for (index, node) in selected.iter().enumerate() {
            let source = author(&s, asset).await;
            let result = command(
                &s,
                ProjectCommand::ApplySemanticAction {
                    asset,
                    request: SemanticActionRequest {
                        request_id: SystemIdGenerator.generate(),
                        target: node_semantic_ref(asset.into_raw(), target, *node),
                        operation: "blueprint.node_delete".parse().unwrap(),
                        arguments: BTreeMap::new(),
                        expected_revision: Some(source.document.revision),
                        dry_run: false,
                    },
                },
            )
            .await;
            assert_eq!(result.to.seq, from.seq + index as u64 + 1);
            assert_eq!(result.history.undo_len, history.undo_len + index + 1);
        }
        let accepted = author(&s, asset).await;
        let after = bytes(&accepted);
        assert_eq!(
            decode_program(&after)
                .unwrap()
                .attachment
                .inline_definition()
                .unwrap()
                .graph(document.main_graph)
                .unwrap()
                .nodes
                .len(),
            nodes - 7
        );
        save(&s).await;
        let saved_author = author(&s, asset).await;
        assert_eq!(bytes(&saved_author), after);
        assert_eq!(
            saved_bytes(&s, asset).await,
            after,
            "formal immutable Saved image"
        );
        std::fs::write(directory.join("saved.bp"), &after).unwrap();
        write_json(
            &directory.join("saved-proof.json"),
            &proof(&s, asset, &saved_author),
        );
        write_json(
            &directory.join("handoff.json"),
            &serde_json::json!({
            "parent_pid":std::process::id(),"asset":asset,"seeded_nodes":nodes,"formal_delete_deltas":7,
            "cursor":s.edit_cursor().unwrap(),"history":s.history_state().unwrap(),
            "selected":selected,"provider_released_before_child":true,"full_published":true,
            "long_history_cold":false,"d_record_format_integrated":false}),
        );
        drop(saved_author);
        drop(accepted);
        drop(initial);
        drop(s);
        drop(p);
    }
    async fn child(directory: &Path) {
        let handoff = read_json(&directory.join("handoff.json"));
        assert_ne!(
            handoff["parent_pid"].as_u64().unwrap(),
            u64::from(std::process::id())
        );
        let mut audit = serde_json::json!({
            "parent_pid":handoff["parent_pid"],"child_pid":std::process::id(),
            "seeded_nodes":handoff["seeded_nodes"],"formal_delete_deltas":7,
            "saved_bytes_equal":null,"full_snapshot_equal":null,"live_order_equal":null,
            "known_roots_equal":null,"undo_seven_exact":null,"redo_seven_exact":null,
            "continue_edit_and_save":null,"actual_allocator_bytes":null,"long_history_cold":false});
        write_json(&directory.join("child-proof.json"), &audit);
        let asset: db::AssetId = serde_json::from_value(handoff["asset"].clone()).unwrap();
        let p = provider(directory, "child-state");
        let s = p
            .open_project(
                ProjectLocator::DesktopPath(directory.join("seven.cell")),
                ProjectAccessMode::Writable,
            )
            .await
            .unwrap();
        let source = author(&s, asset).await;
        let saved = std::fs::read(directory.join("saved.bp")).unwrap();
        let before = std::fs::read(directory.join("before.bp")).unwrap();
        audit["saved_bytes_equal"] =
            serde_json::json!(bytes(&source) == saved && saved_bytes(&s, asset).await == saved);
        write_json(&directory.join("child-proof.json"), &audit);
        assert_eq!(bytes(&source), saved, "new PID exact Saved author bytes");
        assert_eq!(
            saved_bytes(&s, asset).await,
            saved,
            "new PID immutable Saved bytes"
        );
        assert_eq!(
            serde_json::to_value(s.edit_cursor().unwrap()).unwrap(),
            handoff["cursor"]
        );
        assert_eq!(
            serde_json::to_value(s.history_state().unwrap()).unwrap(),
            handoff["history"]
        );
        let actual = proof(&s, asset, &source);
        let expected = read_json(&directory.join("saved-proof.json"));
        write_json(&directory.join("child-open-proof.json"), &actual);
        audit["full_snapshot_equal"] =
            serde_json::json!(actual["snapshot"] == expected["snapshot"]);
        write_json(&directory.join("child-proof.json"), &audit);
        assert_eq!(
            actual["snapshot"], expected["snapshot"],
            "new PID full semantic snapshot"
        );
        let live_orders = |value: &serde_json::Value| {
            value["graphs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|graph| graph["live_order"].clone())
                .collect::<Vec<_>>()
        };
        audit["live_order_equal"] =
            serde_json::json!(live_orders(&actual) == live_orders(&expected));
        audit["known_roots_equal"] = serde_json::json!(actual == expected);
        write_json(&directory.join("child-proof.json"), &audit);
        assert_eq!(
            live_orders(&actual),
            live_orders(&expected),
            "new PID live author ordering"
        );
        let known_equal = actual == expected;
        command(&s, ProjectCommand::Undo).await; // the explicit Saved checkpoint
        for _ in 0..7 {
            command(&s, ProjectCommand::Undo).await;
        }
        audit["undo_seven_exact"] = serde_json::json!(bytes(&author(&s, asset).await) == before);
        write_json(&directory.join("child-proof.json"), &audit);
        assert_eq!(
            bytes(&author(&s, asset).await),
            before,
            "new PID undo seven original delete deltas"
        );
        for _ in 0..7 {
            command(&s, ProjectCommand::Redo).await;
        }
        audit["redo_seven_exact"] = serde_json::json!(bytes(&author(&s, asset).await) == saved);
        write_json(&directory.join("child-proof.json"), &audit);
        assert_eq!(
            bytes(&author(&s, asset).await),
            saved,
            "new PID redo all seven original delete deltas"
        );
        // The eighth step restores the logical Saved selection, separately
        // from the seven authored deletes already checked above.
        assert_eq!(saved_bytes(&s, asset).await, before);
        command(&s, ProjectCommand::Redo).await;
        assert_eq!(saved_bytes(&s, asset).await, saved);
        let current = author(&s, asset).await;
        assert_eq!(proof(&s, asset, &current), expected);
        let document = decode_program(&bytes(&current)).unwrap();
        let node = call(&document);
        let target = GraphTarget::Definition {
            definition: document.attachment.inline_definition().unwrap().id,
            graph: document.main_graph,
        };
        let previous_cursor = s.edit_cursor().unwrap();
        command(
            &s,
            ProjectCommand::ApplySemanticAction {
                asset,
                request: SemanticActionRequest {
                    request_id: SystemIdGenerator.generate(),
                    target: node_semantic_ref(asset.into_raw(), target, node.id),
                    operation: "blueprint.property_set".parse().unwrap(),
                    arguments: BTreeMap::from([
                        (
                            "blueprint.property_name".parse().unwrap(),
                            SemanticValue::Text("blueprint.title".into()),
                        ),
                        (
                            "blueprint.property_value".parse().unwrap(),
                            SemanticValue::Text("G4 new PID continued author".into()),
                        ),
                    ]),
                    expected_revision: Some(current.document.revision),
                    dry_run: false,
                },
            },
        )
        .await;
        assert_eq!(s.edit_cursor().unwrap().seq, previous_cursor.seq + 1);
        let edited = author(&s, asset).await;
        let continued = bytes(&edited);
        let continued_inventory = identity_inventory(&s, asset, &edited);
        assert_eq!(
            call(&decode_program(&continued).unwrap()).title,
            "G4 new PID continued author"
        );
        // A durable, unsaved edit extends the reanchored image through the WAL.
        // The author must advance, while the physical Saved image stays frozen.
        assert_eq!(
            s.flush_session_recovery().await.unwrap(),
            s.edit_cursor().unwrap().seq
        );
        drop(s);
        drop(p);
        let reopen = |state| async move {
            let p = provider(directory, state);
            let session = p
                .open_project(
                    ProjectLocator::DesktopPath(directory.join("seven.cell")),
                    ProjectAccessMode::Writable,
                )
                .await
                .unwrap();
            (p, session)
        };
        let (p, s) = reopen("tail-state").await;
        let tail = author(&s, asset).await;
        assert_eq!(bytes(&tail), continued);
        assert_eq!(identity_inventory(&s, asset, &tail), continued_inventory);
        assert_eq!(saved_bytes(&s, asset).await, saved);
        audit["unsaved_tail_identity_equal"] = serde_json::json!(true);
        write_json(&directory.join("child-proof.json"), &audit);
        save(&s).await;
        drop(s);
        drop(p);
        let (_provider, s) = reopen("second-save-state").await;
        let second = author(&s, asset).await;
        assert_eq!(bytes(&second), continued);
        assert_eq!(identity_inventory(&s, asset, &second), continued_inventory);
        audit["second_save_identity_equal"] = serde_json::json!(true);
        assert_eq!(
            saved_bytes(&s, asset).await,
            continued,
            "continued edit has an exact immutable Saved image"
        );
        audit["continue_edit_and_save"] = serde_json::json!(true);
        write_json(&directory.join("child-proof.json"), &audit);
        assert!(
            known_equal,
            "new PID must retain known/retired root inventory; exact mismatch is preserved in saved-proof.json and child-open-proof.json (D format is not integrated)"
        );
    }
    struct OwnedChild(std::process::Child);
    impl Drop for OwnedChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    fn launch_child(directory: &Path) {
        let mut child = OwnedChild(
            std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    "new_process::local_delete_seven_cold_child",
                    "--nocapture",
                ])
                .env("CELL_G4_COLD_CHILD", directory)
                .stdout(std::fs::File::create(directory.join("child.stdout.log")).unwrap())
                .stderr(std::fs::File::create(directory.join("child.stderr.log")).unwrap())
                .spawn()
                .unwrap(),
        );
        let started = Instant::now();
        loop {
            if let Some(status) = child.0.try_wait().unwrap() {
                assert!(
                    status.success(),
                    "G4 child {} failed {status}; logs {}",
                    child.0.id(),
                    directory.display()
                );
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(120),
                "G4 child exceeded existing cold-process 120-second guard; owned child is killed on drop"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    #[test]
    #[ignore = "explicit task root; seeded graph, seven formal deletions, exact Saved and a new OS PID"]
    fn local_delete_saved_seven_deltas_new_os_process() {
        let root = PathBuf::from(
            std::env::var_os("CELL_G4_COLD_ROOT").expect("CELL_G4_COLD_ROOT under G4 r5"),
        );
        assert!(root.starts_with(TASK));
        let nodes = std::env::var("CELL_G4_COLD_NODES")
            .unwrap_or_else(|_| "9".into())
            .parse::<usize>()
            .unwrap();
        assert!([9, 100, 600, 700].contains(&nodes));
        std::fs::create_dir_all(&root).unwrap();
        let directory = root.join(format!(
            "seeded-{nodes}-{}",
            SystemIdGenerator.generate::<db::ProjectId>()
        ));
        std::fs::create_dir(&directory).unwrap();
        println!(
            "G4_NEW_PID_ARTIFACT {} seeded_nodes={nodes}",
            directory.display()
        );
        pollster::block_on(parent(&directory, nodes));
        launch_child(&directory);
        println!(
            "G4_NEW_PID_RESULT {}",
            read_json(&directory.join("child-proof.json"))
        );
    }
    #[test]
    #[ignore = "subprocess entry; parent must provide task-owned directory"]
    fn local_delete_seven_cold_child() {
        let directory =
            PathBuf::from(std::env::var_os("CELL_G4_COLD_CHILD").expect("CELL_G4_COLD_CHILD"));
        assert!(directory.starts_with(TASK));
        pollster::block_on(child(&directory));
    }
}
