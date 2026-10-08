#![cfg(feature = "memory-first-authoring")]
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_semantics::*;
use cell_storage::MemoryStorage;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

fn name(value: &str) -> SemanticName {
    value.parse().unwrap()
}
#[derive(Default)]
struct Calls {
    full: AtomicUsize,
    encoded: AtomicUsize,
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
        self.inner.prepare_action(asset, revision, request)
    }
    fn transition(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        Ok(Arc::new(Self {
            inner: self.inner.transition(delta, reverse)?,
            calls: self.calls.clone(),
        }))
    }
    fn encode(&self) -> Vec<u8> {
        self.calls.encoded.fetch_add(1, Ordering::SeqCst);
        self.inner.encode()
    }
}
struct Adapter {
    inner: BlueprintProjectAdapter,
    calls: Arc<Calls>,
}
impl ProjectDomainAdapter for Adapter {
    fn domain(&self) -> SemanticName {
        self.inner.domain()
    }
    fn supports(&self, kind: &db::AssetKind) -> bool {
        self.inner.supports(kind)
    }
    fn create_document(&self, asset: db::AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        self.inner.create_document(asset)
    }
    fn working_state_schema(&self) -> Option<&str> {
        self.inner.working_state_schema()
    }
    fn open_working_state(
        &self,
        asset: db::AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        self.calls.full.fetch_add(1, Ordering::SeqCst);
        self.inner.open_working_state(asset, bytes).map(|state| {
            state.map(|inner| {
                Arc::new(State {
                    inner,
                    calls: self.calls.clone(),
                }) as Arc<dyn ProjectDomainWorkingState>
            })
        })
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.calls.full.fetch_add(1, Ordering::SeqCst);
        self.inner.validate_document(bytes)
    }
    fn apply_action(
        &self,
        asset: db::AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        self.calls.full.fetch_add(1, Ordering::SeqCst);
        self.inner.apply_action(asset, bytes, revision, request)
    }
    fn query_snapshot_with_project(
        &self,
        project: db::ProjectId,
        asset: db::AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        self.calls.full.fetch_add(1, Ordering::SeqCst);
        self.inner
            .query_snapshot_with_project(project, asset, bytes, revision)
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
        self.calls.full.fetch_add(1, Ordering::SeqCst);
        self.inner.validate_relations(asset, bytes, sources)
    }
}
struct Fixture {
    session: ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    asset: db::AssetId,
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
    doc: BlueprintProgramDocument,
    target: GraphTarget,
    nodes: Vec<NodeId>,
    outer: PresentationId,
    inner: PresentationId,
    calls: Arc<Calls>,
}
impl Fixture {
    async fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(320_000_000);
        let asset = ids.generate();
        let mut definition = BlueprintDefinition::new(ids.generate());
        let graph = ids.generate();
        let mut data = GraphData::default();
        for index in 0..4 {
            data.push_node(
                NodeData::new(ids.generate(), NodeTemplate::Float),
                [10. + index as f32 * 40., 20.],
            );
        }
        let nodes: Vec<_> = data.nodes.iter().map(|node| node.id).collect();
        let outer = ids.generate();
        let inner = ids.generate();
        data.presentation.groups.insert(
            outer,
            CollapsedGroup {
                id: outer,
                title: "outer".into(),
                members: nodes[..3].to_vec(),
                parent: None,
                position: [0.1, 0.1],
                size: [320., 180.],
            },
        );
        data.presentation.groups.insert(
            inner,
            CollapsedGroup {
                id: inner,
                title: "inner".into(),
                members: nodes[..2].to_vec(),
                parent: Some(outer),
                position: [5.1, 5.1],
                size: [180., 100.],
            },
        );
        definition.graphs.push(GraphDefinition {
            id: graph,
            name: "Groups".into(),
            locals: vec![],
            data,
        });
        definition.main_event_graph = Some(graph);
        let target = GraphTarget::Definition {
            definition: definition.id,
            graph,
        };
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
        doc.validate().unwrap();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = db::ResourceCatalog::new(ids.generate(), "Group movement");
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
                path: db::AssetPath::new("Groups.bp").unwrap(),
                display_name: "Groups".into(),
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
        let mut session = ProjectResourceSession::create(
            MemoryStorage::default(),
            state,
            ProjectAccessMode::Writable,
            ids,
            Default::default(),
        )
        .await
        .unwrap();
        let calls = Arc::new(Calls::default());
        session
            .register_domain_adapter(Arc::new(Adapter {
                inner: BlueprintProjectAdapter::new(),
                calls: calls.clone(),
            }))
            .unwrap();
        Self {
            session,
            asset,
            principal,
            ids: SequenceIdGenerator::new(330_000_000),
            doc,
            target,
            nodes,
            outer,
            inner,
            calls,
        }
    }
    fn command(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "Move group".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }
    fn copy(&self) -> &ProjectWorkingCopy {
        &self.session.state().working_copies[&self.asset]
    }
    fn definition(&self) -> BlueprintDefinition {
        project_working_definition(&self.copy().bytes)
            .map(|lease| lease.materialize())
            .unwrap_or_else(|| {
                decode_program(&self.copy().bytes)
                    .unwrap()
                    .attachment
                    .inline_definition()
                    .unwrap()
                    .clone()
            })
    }
    fn move_request(&mut self, nodes: &[NodeId], delta: [f32; 2]) -> SemanticActionRequest {
        let data = &self.definition().graphs[0].data;
        let editor = BlueprintEditor::from_graph_data(data).unwrap();
        let positions: Vec<_> = nodes
            .iter()
            .map(|id| {
                let old = data
                    .node_presentation(data.nodes.iter().find(|node| node.id == *id).unwrap())
                    .position;
                (*id, math::Vec2::new(old[0] + delta[0], old[1] + delta[1]))
            })
            .collect();
        let plan = author_commands::BlueprintAuthorPlan::from_kind_for_graph(
            self.asset,
            self.target,
            &editor,
            BlueprintEditKind::MoveMany { positions },
        )
        .unwrap()
        .unwrap();
        assert_eq!(plan.operation, "blueprint.nodes_move");
        SemanticActionRequest {
            request_id: self.ids.generate(),
            target: plan.target,
            operation: name(plan.operation),
            arguments: plan.arguments,
            expected_revision: Some(self.copy().revision),
            dry_run: false,
        }
    }
    async fn accept(&mut self, command: ProjectCommand) -> ProjectSessionEditResult {
        let request = ProjectSessionEditRequest {
            expected: self.session.edit_cursor(),
            command: self.command(command),
        };
        let result = self.session.accept_in_session(&request).await;
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            result.diagnostics
        );
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        result
    }
    async fn move_many(&mut self, nodes: &[NodeId], delta: [f32; 2]) -> ProjectSessionEditResult {
        let request = self.move_request(nodes, delta);
        self.accept(ProjectCommand::ApplySemanticAction {
            asset: self.asset,
            request,
        })
        .await
    }
    async fn reopen_recovery(self) -> Self {
        let Fixture {
            session,
            asset,
            principal,
            ids,
            doc,
            target,
            nodes,
            outer,
            inner,
            calls,
        } = self;
        let history = session.history_state();
        let cursor = session.edit_cursor();
        let mut reopened = ProjectResourceSession::open(
            session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(360_000_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(Adapter {
                inner: BlueprintProjectAdapter::new(),
                calls: calls.clone(),
            }))
            .unwrap();
        let candidates = reopened.recovery_candidates().await.unwrap();
        assert_eq!(candidates.len(), 1);
        let restored = reopened
            .restore_recovery_segments(&principal, &candidates[0].paths)
            .await
            .unwrap();
        assert_eq!(restored.recovery_synced_seq, cursor.seq);
        assert_eq!(reopened.edit_cursor(), cursor);
        assert_eq!(reopened.history_state(), history);
        Self {
            session: reopened,
            asset,
            principal,
            ids,
            doc,
            target,
            nodes,
            outer,
            inner,
            calls,
        }
    }
}

fn full_snapshot(
    asset: db::AssetId,
    revision: u64,
    doc: &BlueprintProgramDocument,
) -> SemanticSnapshot {
    let mut snapshot = attachment_authoring::shared_attachment_snapshot(
        asset.into_raw(),
        revision,
        Some(&doc.attachment),
        None,
        &StandaloneBehaviorHost,
    )
    .unwrap();
    for node in &mut snapshot.nodes {
        node.affordances
            .retain(|action| action.operation.as_str() != "behavior.remove");
    }
    snapshot
        .nodes
        .iter_mut()
        .find(|node| node.reference == behavior::behavior_owner_ref(asset.into_raw()))
        .unwrap()
        .properties
        .insert(
            name("blueprint.main_graph"),
            SemanticProperty {
                value: SemanticValue::Text(doc.main_graph.to_string()),
                mutable: false,
                sensitive: false,
            },
        );
    snapshot.canonicalize();
    snapshot
}

/// Sparse receipts must reconstruct the exact persisted before/after graph.
/// The graph-record serialization is redundant transport; unchanged author
/// fields, parent links, logic and connections must survive reconstruction.
fn assert_sparse_complete(
    asset: db::AssetId,
    target: GraphTarget,
    before: &BlueprintDefinition,
    after: &BlueprintDefinition,
    changes: &[ProjectChange],
) {
    let mut reconstructed = before.clone();
    let mut reverse = after.clone();
    let mut semantic = 0;
    for change in changes {
        let ProjectChange::Semantic {
            asset: owner, diff, ..
        } = change
        else {
            continue;
        };
        assert_eq!(*owner, asset);
        semantic += 1;
        for change in &diff.changes {
            let SemanticChange::PropertyChanged {
                target: reference,
                property,
                before: old,
                after: new,
            } = change
            else {
                panic!("unexpected move diff {change:?}");
            };
            let (Some(old), Some(new)) = (old, new) else {
                panic!("move diff requires exact old/new values");
            };
            match property.as_str() {
                "blueprint.position_x" | "blueprint.position_y" => {
                    let (owner, graph, node) = parse_node_target(reference).unwrap();
                    assert_eq!((owner, graph), (asset.into_raw(), target));
                    let axis = usize::from(property.as_str().ends_with('y'));
                    let old_position =
                        before.graphs[0].data.presentation.nodes[&node].position[axis];
                    let new_position =
                        after.graphs[0].data.presentation.nodes[&node].position[axis];
                    assert_eq!(*old, SemanticValue::Number(f64::from(old_position)));
                    assert_eq!(*new, SemanticValue::Number(f64::from(new_position)));
                }
                "behavior.node_presentation" => {
                    let (owner, graph, node) = parse_node_target(reference).unwrap();
                    assert_eq!((owner, graph), (asset.into_raw(), target));
                    let decode = |value: &SemanticValue| {
                        let SemanticValue::Text(text) = value else {
                            panic!("typed presentation required");
                        };
                        serde_json::from_str::<Option<NodePresentation>>(text)
                            .unwrap()
                            .unwrap()
                    };
                    let old = decode(old);
                    let new = decode(new);
                    assert_eq!(reconstructed.graphs[0].data.presentation.nodes[&node], old);
                    assert_eq!(reverse.graphs[0].data.presentation.nodes[&node], new);
                    reconstructed.graphs[0]
                        .data
                        .presentation
                        .nodes
                        .insert(node, new);
                    reverse.graphs[0].data.presentation.nodes.insert(node, old);
                }
                "behavior.group_presentation" => {
                    assert_eq!(*reference, graph_semantic_ref(asset.into_raw(), target));
                    let decode = |value: &SemanticValue| {
                        let SemanticValue::Text(text) = value else {
                            panic!("typed group required");
                        };
                        let json: serde_json::Value = serde_json::from_str(text).unwrap();
                        (
                            serde_json::from_value::<PresentationId>(json["id"].clone()).unwrap(),
                            serde_json::from_value::<CollapsedGroup>(json["group"].clone())
                                .unwrap(),
                        )
                    };
                    let (id, old) = decode(old);
                    let (new_id, new) = decode(new);
                    assert_eq!(id, new_id);
                    assert_eq!(reconstructed.graphs[0].data.presentation.groups[&id], old);
                    assert_eq!(reverse.graphs[0].data.presentation.groups[&id], new);
                    reconstructed.graphs[0]
                        .data
                        .presentation
                        .groups
                        .insert(id, new);
                    reverse.graphs[0].data.presentation.groups.insert(id, old);
                }
                _ => panic!("unaccounted move field {property}"),
            }
        }
    }
    assert_eq!(semantic, 1);
    assert_eq!(
        &reconstructed, after,
        "receipt must cover every actual persisted modification"
    );
    assert_eq!(
        &reverse, before,
        "exact old values must reconstruct the previous image"
    );
}

#[test]
fn typed_group_move_many_diff_undo_recovery_save_reopen_without_warm_codec_fallback() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let unrelated = f.nodes[3];
        f.move_many(&[unrelated], [1., 0.]).await;
        f.calls.full.store(0, Ordering::SeqCst);
        f.calls.encoded.store(0, Ordering::SeqCst);
        let initial = f.definition();
        let published = f.session.revision();
        let history = f.session.history_state().undo_len;
        let inner_members = f.nodes[..2].to_vec();
        let receipt = f.move_many(&inner_members, [128., 64.]).await;
        let partial = f.definition();
        assert_eq!(
            partial.graphs[0].data.presentation.groups[&f.outer],
            initial.graphs[0].data.presentation.groups[&f.outer]
        );
        assert_ne!(
            partial.graphs[0].data.presentation.groups[&f.inner].position,
            initial.graphs[0].data.presentation.groups[&f.inner].position
        );
        assert_sparse_complete(f.asset, f.target, &initial, &partial, &receipt.changes);
        assert_eq!(f.session.history_state().undo_len, history + 1);
        let whole = f.nodes[..3].to_vec();
        let receipt = f.move_many(&whole, [2048., 2048.]).await;
        let moved = f.definition();
        assert_sparse_complete(f.asset, f.target, &partial, &moved, &receipt.changes);
        for id in [f.outer, f.inner] {
            assert_ne!(
                moved.graphs[0].data.presentation.groups[&id].position,
                partial.graphs[0].data.presentation.groups[&id].position
            );
        }
        let receipt = f.accept(ProjectCommand::Undo).await;
        assert_eq!(
            f.definition(),
            partial,
            "f32 card rounding must not break exact Undo"
        );
        assert_sparse_complete(f.asset, f.target, &moved, &partial, &receipt.changes);
        let receipt = f.accept(ProjectCommand::Redo).await;
        assert_eq!(f.definition(), moved);
        assert_sparse_complete(f.asset, f.target, &partial, &moved, &receipt.changes);
        assert_eq!(f.session.revision(), published);
        assert!(!f.copy().bytes.is_materialized());
        f.session.flush_recovery().await.unwrap();
        assert_eq!(f.calls.full.load(Ordering::SeqCst), 0);
        assert_eq!(f.calls.encoded.load(Ordering::SeqCst), 0);
        f = f.reopen_recovery().await;
        assert_eq!(
            f.definition(),
            moved,
            "recovery must replay card and member geometry together"
        );
        f.calls.full.store(0, Ordering::SeqCst);
        f.calls.encoded.store(0, Ordering::SeqCst);
        let undo = f.accept(ProjectCommand::Undo).await;
        assert_eq!(f.definition(), partial);
        assert_sparse_complete(f.asset, f.target, &moved, &partial, &undo.changes);
        f.accept(ProjectCommand::Redo).await;
        assert_eq!(f.definition(), moved);
        assert_eq!(f.calls.full.load(Ordering::SeqCst), 0);
        assert_eq!(f.calls.encoded.load(Ordering::SeqCst), 0);
        let cursor = f.session.edit_cursor();
        let command = f.command(ProjectCommand::SaveAll);
        let saved = f.session.save_all_in_session(&command, cursor).await;
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            saved.command.diagnostics
        );
        let asset = f.asset;
        let storage = f.session.into_storage();
        let mut reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(340_000_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
            .unwrap();
        let doc = decode_program(&reopened.state().working_copies[&asset].bytes).unwrap();
        assert_eq!(doc.attachment.inline_definition().unwrap(), &moved);
    });
}

#[test]
fn legacy_move_many_uses_group_helper_and_rejects_bad_last_coordinate_atomically() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let nodes = f.nodes[..3].to_vec();
        let before = f.copy().clone();
        let request = f.move_request(&nodes, [2048., 2048.]);
        let mut editor = BlueprintEditor::from_graph_data(
            &f.doc.attachment.inline_definition().unwrap().graphs[0].data,
        )
        .unwrap();
        let original = editor.to_graph_data().unwrap();
        let mut bad = request.clone();
        if let SemanticValue::List(points) =
            bad.arguments.get_mut(&name("blueprint.positions")).unwrap()
        {
            *points.last_mut().unwrap() = SemanticValue::List(vec![
                SemanticValue::Number(10_000_001.),
                SemanticValue::Number(0.),
            ]);
        }
        assert!(
            apply_semantic_request_for_graph(
                &mut editor,
                &BlueprintNodeRegistry::new(),
                f.asset.into_raw(),
                f.target,
                &bad
            )
            .is_err()
        );
        assert_eq!(editor.to_graph_data().unwrap(), original);
        let command = f.command(ProjectCommand::ApplySemanticAction {
            asset: f.asset,
            request,
        });
        let plan = f.session.prepare_command(&command).await.unwrap();
        assert_eq!(f.copy(), &before);
        let applied = f.session.apply_prepared(plan).await;
        assert_eq!(applied.status, ProjectCommandStatus::Applied);
        let after = decode_program(&f.copy().bytes).unwrap();
        let expected = diff_complete_snapshots(
            &full_snapshot(f.asset, before.revision, &f.doc),
            &full_snapshot(f.asset, f.copy().revision, &after),
        )
        .unwrap();
        let semantic: Vec<_> = applied
            .diff
            .changes
            .iter()
            .filter_map(|change| match change {
                ProjectChange::Semantic { asset, diff, .. } if *asset == f.asset => Some(diff),
                _ => None,
            })
            .collect();
        assert_eq!(
            semantic,
            vec![&expected],
            "byte reducer Diff equals actual complete snapshots"
        );
        let data = &after.attachment.inline_definition().unwrap().graphs[0].data;
        for id in [f.outer, f.inner] {
            assert_ne!(
                data.presentation.groups[&id].position,
                original.presentation.groups[&id].position
            );
        }
        let undo = f.command(ProjectCommand::Undo);
        let result = f.session.execute(&undo).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(f.copy(), &before);
        let redo = f.command(ProjectCommand::Redo);
        assert_eq!(
            f.session.execute(&redo).await.status,
            ProjectCommandStatus::Applied
        );
        let save = f.command(ProjectCommand::SaveAll);
        assert_eq!(
            f.session.execute(&save).await.status,
            ProjectCommandStatus::Applied
        );
        let asset = f.asset;
        let storage = f.session.into_storage();
        let mut reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(350_000_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
            .unwrap();
        assert_eq!(
            decode_program(&reopened.state().working_copies[&asset].bytes).unwrap(),
            after
        );
    });
}

#[test]
fn group_replay_rejects_missing_card_and_inconsistent_member_or_card_offsets() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let bytes = encode_program(&f.doc).unwrap();
        let state = BlueprintProjectAdapter::new()
            .open_working_state(f.asset, &bytes)
            .unwrap()
            .unwrap();
        let nodes = f.nodes[..3].to_vec();
        let request = f.move_request(&nodes, [2048., 2048.]);
        let prepared = state.prepare_action(f.asset, 0, &request).unwrap().unwrap();
        let mut missing = prepared.delta.clone();
        missing["groups"] = serde_json::json!([]);
        assert!(state.transition(&missing, false).is_err());
        let mut bad_card = prepared.delta.clone();
        let x = bad_card["groups"][0]["after"]["position"][0]
            .as_f64()
            .unwrap();
        bad_card["groups"][0]["after"]["position"][0] = (x + 10.).into();
        assert!(state.transition(&bad_card, false).is_err());
        let mut bad_member = prepared.delta.clone();
        let x = bad_member["moves"][0]["after"]["position"][0]
            .as_f64()
            .unwrap();
        bad_member["moves"][0]["after"]["position"][0] = (x + 10.).into();
        assert!(state.transition(&bad_member, false).is_err());
        let moved = state.transition(&prepared.delta, false).unwrap();
        assert!(moved.transition(&missing, true).is_err());
        let restored = moved.transition(&prepared.delta, true).unwrap();
        assert_eq!(restored.encode(), bytes);
    });
}
