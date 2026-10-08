//! Formal ProjectSession acceptance. Production code belongs to the main worker.
mod support {
    #![allow(dead_code)]
    pub use blueprint_editor::*;
    pub use cell_id::{IdGeneratorExt, SequenceIdGenerator, SystemIdGenerator};
    use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
    pub use cell_project::*;
    pub use cell_semantics::*;
    use cell_storage::{MemoryStorage, OperationContext, Storage, VirtualPath};
    pub use std::{
        collections::{BTreeMap, BTreeSet},
        sync::Arc,
    };
    pub type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
    pub struct Fixture {
        pub principal: PrincipalContext,
        pub ids: SequenceIdGenerator,
        pub asset: db::AssetId,
        pub target: GraphTarget,
        pub session: Session,
    }
    pub fn name(key: &str) -> SemanticName {
        key.parse().unwrap()
    }
    pub fn body(doc: &BlueprintProgramDocument) -> &BlueprintDefinition {
        doc.attachment.inline_definition().unwrap()
    }
    pub fn body_mut(doc: &mut BlueprintProgramDocument) -> &mut BlueprintDefinition {
        match &mut doc.attachment.source {
            BehaviorSource::Inline { definition } => definition,
            _ => unreachable!(),
        }
    }
    pub fn pin(def: &BlueprintDefinition, graph: GraphId, id: NodeId, key: &str) -> BlueprintPinId {
        let node = def
            .graph(graph)
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap();
        node.pins[(0..node.pin_count())
            .find(|i| node.pin(*i).unwrap().id.as_ref() == key)
            .unwrap()]
    }
    pub fn sample_document(ids: &mut SequenceIdGenerator) -> BlueprintProgramDocument {
        let mut def = BlueprintDefinition::new(ids.generate());
        let graph = ids.generate();
        let begin = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
        let a = NodeData::new(ids.generate(), NodeTemplate::Float);
        let b = NodeData::new(ids.generate(), NodeTemplate::Float);
        let sum = NodeData::new(ids.generate(), NodeTemplate::Add);
        let print = NodeData::new(ids.generate(), NodeTemplate::PrintString);
        let (begin_id, a_id, b_id, sum_id, print_id) = (begin.id, a.id, b.id, sum.id, print.id);
        let mut data = GraphData::default();
        for (mut n, p, value) in [
            (begin, [0., 0.], None),
            (a, [30., 90.], Some(3.)),
            (b, [230., 170.], Some(4.)),
            (sum, [440., 270.], None),
            (print, [760., 120.], None),
        ] {
            if let Some(v) = value {
                n.property = NodeProperty::Float(v);
            }
            data.push_node(n, p);
        }
        def.graphs.push(GraphDefinition {
            id: graph,
            name: "Main".into(),
            locals: vec![],
            data,
        });
        def.main_event_graph = Some(graph);
        let event = ids.generate();
        def.events.push(EventDeclaration {
            id: event,
            name: "Ready".into(),
            parameters: vec![],
            host_event: Some("blueprint.ready".into()),
            entry: Some(begin_id),
        });
        def.handlers.push(EventHandlerDeclaration {
            id: ids.generate(),
            event,
            graph,
            entry: begin_id,
            target: None,
            host_event: "blueprint.ready".into(),
        });
        for (from, out, to, input) in [
            (begin_id, "then", print_id, "exec"),
            (a_id, "value", sum_id, "a"),
            (b_id, "value", sum_id, "b"),
            (sum_id, "result", print_id, "value"),
        ] {
            let e = ConnectionData {
                from_node: from,
                from_pin: pin(&def, graph, from, out),
                to_node: to,
                to_pin: pin(&def, graph, to, input),
            };
            def.graphs[0].data.connections.push(e);
        }
        BlueprintProgramDocument::new(
            BehaviorAttachment::from_inline(
                ids.generate(),
                EmbeddedBehavior {
                    definition: def,
                    slot: Default::default(),
                },
            ),
            graph,
        )
    }
    impl Fixture {
        pub async fn new() -> Self {
            let mut ids = SequenceIdGenerator::new(91_000_000);
            let asset = ids.generate();
            let doc = sample_document(&mut ids);
            Self::from_document(asset, doc, Arc::new(BlueprintProjectAdapter::new())).await
        }
        pub async fn from_document(
            asset: db::AssetId,
            doc: BlueprintProgramDocument,
            adapter: Arc<dyn ProjectDomainAdapter>,
        ) -> Self {
            doc.validate().unwrap();
            let target = GraphTarget::Definition {
                definition: body(&doc).id,
                graph: doc.main_graph,
            };
            let mut ids = SequenceIdGenerator::new(92_000_000);
            let principal = PrincipalContext::new(ids.generate());
            let mut catalog = db::ResourceCatalog::new(ids.generate(), "Blueprint acceptance");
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
                    path: db::AssetPath::new("Blueprints/Acceptance.bp").unwrap(),
                    display_name: "Acceptance".into(),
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
            session.register_domain_adapter(adapter).unwrap();
            Self {
                principal,
                ids: SequenceIdGenerator::new(93_000_000),
                asset,
                target,
                session,
            }
        }
        pub fn copy(&self) -> ProjectWorkingCopy {
            self.session.state().working_copies[&self.asset].clone()
        }
        pub fn document(&self) -> BlueprintProgramDocument {
            decode_program(&self.copy().bytes).unwrap()
        }
        pub fn graph_ref(&self) -> SemanticRef {
            graph_semantic_ref(self.asset.into_raw(), self.target)
        }
        pub fn node_ref(&self, id: NodeId) -> SemanticRef {
            node_semantic_ref(self.asset.into_raw(), self.target, id)
        }
        pub fn action(
            &mut self,
            target: SemanticRef,
            operation: &str,
            arguments: BTreeMap<SemanticName, SemanticValue>,
        ) -> SemanticActionRequest {
            SemanticActionRequest {
                request_id: self.ids.generate(),
                target,
                operation: name(operation),
                arguments,
                expected_revision: Some(self.copy().revision),
                dry_run: false,
            }
        }
        pub fn project_request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
            ProjectCommandRequest {
                command_id: self.ids.generate(),
                expected_revision: self.session.revision(),
                principal: self.principal.clone(),
                label: "Blueprint project acceptance".into(),
                merge_key: None,
                dry_run: false,
                command,
            }
        }
        pub fn edit_command(&self, request: SemanticActionRequest) -> ProjectCommand {
            ProjectCommand::ApplySemanticAction {
                asset: self.asset,
                request,
            }
        }
        pub async fn execute(&mut self, command: ProjectCommand) -> ProjectCommandResult {
            let request = self.project_request(command);
            let result = self.session.execute(&request).await;
            assert_eq!(
                result.status,
                ProjectCommandStatus::Applied,
                "{:?}",
                result.diagnostics
            );
            result
        }
        pub async fn apply(&mut self, request: SemanticActionRequest) -> ProjectCommandResult {
            self.execute(self.edit_command(request)).await
        }
        pub fn editor(&self) -> BlueprintEditor {
            BlueprintProjectAdapter::new()
                .decode_graph(&self.copy().bytes, Some(self.target))
                .unwrap()
                .1
        }
        pub async fn save_reopen(mut self, label: &str) -> BlueprintProgramDocument {
            let expected = self.document();
            self.execute(ProjectCommand::CommitWorkingCopy {
                asset: self.asset,
                message: label.into(),
            })
            .await;
            assert!(!self.copy().dirty);
            let bytes = self.copy().bytes.as_ref().to_vec();
            let path: VirtualPath = "project://Content/Blueprints/Acceptance.bp"
                .parse()
                .unwrap();
            assert_eq!(
                self.session
                    .storage()
                    .read(&path, &OperationContext::default())
                    .unwrap(),
                bytes
            );
            artifact(&format!("{label}.bp"), &bytes);
            let mut reopened = ProjectResourceSession::open(
                self.session.into_storage(),
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(94_000_000),
                Default::default(),
            )
            .await
            .unwrap();
            reopened
                .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
                .unwrap();
            let copy = &reopened.state().working_copies[&self.asset];
            assert!(!copy.dirty);
            assert!(!reopened.history_state().can_undo);
            assert_eq!(copy.bytes.as_ref(), bytes.as_slice());
            let doc = decode_program(&copy.bytes).unwrap();
            assert_eq!(doc, expected);
            doc
        }
    }
    /// Complete official author projection, matching the standalone envelope.
    /// Public query projections intentionally remove graph persistence records.
    pub fn complete_snapshot(asset: db::AssetId, copy: &ProjectWorkingCopy) -> SemanticSnapshot {
        let doc = decode_program(&copy.bytes).unwrap();
        let mut snapshot = attachment_authoring::shared_attachment_snapshot(
            asset.into_raw(),
            copy.revision,
            Some(&doc.attachment),
            None,
            &StandaloneBehaviorHost,
        )
        .unwrap();
        for node in &mut snapshot.nodes {
            node.affordances
                .retain(|a| a.operation.as_str() != "behavior.remove");
        }
        snapshot
            .nodes
            .iter_mut()
            .find(|n| n.reference == behavior::behavior_owner_ref(asset.into_raw()))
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
        assert!(snapshot.next_cursor.is_none());
        assert!(snapshot.scope.is_none());
        snapshot
    }
    pub fn assert_complete_diff(
        asset: db::AssetId,
        changes: &[ProjectChange],
        before: &ProjectWorkingCopy,
        after: &ProjectWorkingCopy,
    ) {
        let expected = diff_complete_snapshots(
            &complete_snapshot(asset, before),
            &complete_snapshot(asset, after),
        )
        .unwrap();
        let diffs: Vec<_> = changes
            .iter()
            .filter_map(|c| match c {
                ProjectChange::Semantic {
                    asset: a,
                    diff,
                    before_author_revision,
                    after_author_revision,
                } if *a == asset => Some((diff, before_author_revision, after_author_revision)),
                _ => None,
            })
            .collect();
        assert_eq!(
            diffs.len(),
            1,
            "one complete semantic diff per author transaction"
        );
        assert_eq!(
            diffs[0].0, &expected,
            "authoritative complete snapshot comparison"
        );
        assert_eq!(*diffs[0].1, Some(before.revision));
        assert_eq!(*diffs[0].2, Some(after.revision));
        assert_eq!(
            changes
                .iter()
                .filter(
                    |c| matches!(c,ProjectChange::WorkingCopyChanged { asset: a,.. } if *a==asset)
                )
                .count(),
            1
        );
    }
    pub fn assert_gui_request(
        f: &Fixture,
        direct: &SemanticActionRequest,
        kind: BlueprintEditKind,
    ) {
        let plan = author_commands::BlueprintAuthorPlan::from_kind_for_graph(
            f.asset,
            f.target,
            &f.editor(),
            kind,
        )
        .unwrap()
        .unwrap();
        assert_eq!(plan.graph, f.target);
        assert_eq!(plan.target, direct.target);
        assert_eq!(plan.operation, direct.operation.as_str());
        assert_eq!(plan.arguments, direct.arguments);
    }
    pub fn artifact(label: &str, bytes: &[u8]) {
        if let Ok(root) = std::env::var("CELL_BLUEPRINT_ACCEPTANCE_DIR") {
            let root = std::path::Path::new(&root);
            std::fs::create_dir_all(root).unwrap();
            std::fs::write(root.join(label), bytes).unwrap();
        }
    }
}
use blueprint_editor::organization::{Alignment, OrganizationOperation};
use support::*;

async fn organize(f: &mut Fixture, operation: OrganizationOperation) {
    let request = f.action(
        f.graph_ref(),
        "blueprint.organize",
        BTreeMap::from([(
            name("blueprint.organization"),
            operation.to_semantic_value().unwrap(),
        )]),
    );
    assert_gui_request(f, &request, BlueprintEditKind::Organize { operation });
    let before = f.copy();
    let old_doc = f.document();
    let history = f.session.history_state().undo_len;
    let revision = f.session.revision();
    let command = f.project_request(f.edit_command(request));
    let prepared = f.session.prepare_command(&command).await.unwrap();
    assert_eq!(f.copy(), before);
    assert_eq!(f.session.revision(), revision);
    assert_eq!(f.session.history_state().undo_len, history);
    let prepared_changes = prepared.changes().to_vec();
    let result = f.session.apply_prepared(prepared).await;
    assert_eq!(
        result.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.diagnostics
    );
    assert_eq!(result.diff.changes, prepared_changes);
    assert_eq!(f.session.revision(), revision.next().unwrap());
    assert_eq!(f.session.history_state().undo_len, history + 1);
    let after = f.copy();
    let doc = f.document();
    assert_complete_diff(f.asset, &result.diff.changes, &before, &after);
    assert_eq!(
        body(&old_doc).graphs[0].data.nodes,
        body(&doc).graphs[0].data.nodes
    );
    assert_eq!(
        body(&old_doc).graphs[0].data.connections,
        body(&doc).graphs[0].data.connections
    );
    assert_eq!(old_doc.attachment.slot, doc.attachment.slot);
    let undone = f.execute(ProjectCommand::Undo).await;
    assert_eq!(f.copy(), before);
    assert_complete_diff(f.asset, &undone.diff.changes, &after, &before);
    let redone = f.execute(ProjectCommand::Redo).await;
    assert_eq!(f.copy(), after);
    assert_complete_diff(f.asset, &redone.diff.changes, &before, &after);
}

#[test]
fn organization_commands_are_atomic_complete_reversible_and_persistent() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let initial = f.document();
        let members: Vec<_> = body(&initial).graphs[0]
            .data
            .nodes
            .iter()
            .filter(|n| matches!(n.template, NodeTemplate::Float | NodeTemplate::Add))
            .map(|n| n.id)
            .collect();
        organize(
            &mut f,
            OrganizationOperation::Align {
                nodes: members.clone(),
                alignment: Alignment::Left,
            },
        )
        .await;
        let aligned = f.document();
        for id in &members {
            assert_eq!(
                body(&aligned).graphs[0].data.presentation.nodes[id].position[0],
                30.
            );
        }
        let group = f.ids.generate();
        let comment = f.ids.generate();
        let route = f.ids.generate();
        organize(
            &mut f,
            OrganizationOperation::Collapse {
                group: CollapsedGroup {
                    id: group,
                    title: "Calculation".into(),
                    members: members.clone(),
                    parent: None,
                    position: [30., 90.],
                    size: [240., 140.],
                },
            },
        )
        .await;
        organize(
            &mut f,
            OrganizationOperation::PutComment {
                comment: CommentBox {
                    id: comment,
                    title: "Author note".into(),
                    members: members.clone(),
                    position: [0., 0.],
                    size: [700., 700.],
                    color: [0.2, 0.3, 0.5, 1.],
                },
            },
        )
        .await;
        organize(
            &mut f,
            OrganizationOperation::PutRoute {
                route: WireRoute {
                    id: route,
                    connection: body(&initial).graphs[0].data.connections[1].clone(),
                    points: vec![[120., 80.], [300., 200.]],
                    name: Some("Input value".into()),
                },
            },
        )
        .await;
        let reopened = f.save_reopen("organization-project").await;
        let p = &body(&reopened).graphs[0].data.presentation;
        assert_eq!(p.groups[&group].members, members);
        assert!(p.comments.contains_key(&comment));
        assert!(p.routes.contains_key(&route));
        assert_eq!(
            body(&initial).graphs[0].data.nodes,
            body(&reopened).graphs[0].data.nodes
        );
    });
}

#[test]
fn invalid_organization_and_foreign_graph_do_not_change_history_or_authority() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let members: Vec<_> = body(&f.document()).graphs[0]
            .data
            .nodes
            .iter()
            .filter(|n| n.template == NodeTemplate::Float)
            .map(|n| n.id)
            .collect();
        organize(
            &mut f,
            OrganizationOperation::Align {
                nodes: members.clone(),
                alignment: Alignment::Left,
            },
        )
        .await;
        for (target, operation) in [
            (
                f.graph_ref(),
                OrganizationOperation::Align {
                    nodes: vec![members[0], members[0]],
                    alignment: Alignment::Right,
                },
            ),
            (
                graph_semantic_ref(
                    SystemIdGenerator.generate::<db::AssetId>().into_raw(),
                    f.target,
                ),
                OrganizationOperation::Align {
                    nodes: members.clone(),
                    alignment: Alignment::Right,
                },
            ),
            (
                f.graph_ref(),
                OrganizationOperation::Collapse {
                    group: CollapsedGroup {
                        id: SystemIdGenerator.generate(),
                        title: "Foreign member".into(),
                        members: vec![SystemIdGenerator.generate()],
                        parent: None,
                        position: [0., 0.],
                        size: [200., 100.],
                    },
                },
            ),
        ] {
            let before = f.copy();
            let revision = f.session.revision();
            let history = f.session.history_state();
            let request = f.action(
                target,
                "blueprint.organize",
                BTreeMap::from([(
                    name("blueprint.organization"),
                    operation.to_semantic_value().unwrap(),
                )]),
            );
            let command = f.project_request(f.edit_command(request));
            let result = f.session.execute(&command).await;
            assert_ne!(result.status, ProjectCommandStatus::Applied);
            assert!(result.diff.changes.is_empty());
            assert_eq!(f.copy(), before);
            assert_eq!(f.session.revision(), revision);
            assert_eq!(f.session.history_state(), history);
        }
    });
}

#[test]
fn human_paired_geometry_matches_agent_and_logic_only_create_stays_without_author_layout() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let kind = BlueprintNodeRegistry::new()
            .definition(NodeTemplate::Float)
            .kind
            .to_string();
        let existing = body(&f.document()).graphs[0]
            .data
            .nodes
            .iter()
            .find(|n| n.template == NodeTemplate::Float)
            .unwrap()
            .id;
        let before_ids: BTreeSet<_> = body(&f.document()).graphs[0]
            .data
            .nodes
            .iter()
            .map(|n| n.id)
            .collect();
        let paired = f.action(
            f.graph_ref(),
            "blueprint.node_create",
            BTreeMap::from([
                (
                    name("blueprint.node_kind"),
                    SemanticValue::Text(kind.clone()),
                ),
                (name("blueprint.position_x"), SemanticValue::Number(900.)),
                (name("blueprint.position_y"), SemanticValue::Number(410.)),
            ]),
        );
        assert_gui_request(
            &f,
            &paired,
            BlueprintEditKind::Create {
                template: NodeTemplate::Float,
                position: math::Vec2::new(900., 410.),
            },
        );
        let before = f.copy();
        let applied = f.apply(paired).await;
        let after = f.copy();
        assert_complete_diff(f.asset, &applied.diff.changes, &before, &after);
        let doc = f.document();
        let paired_id = body(&doc).graphs[0]
            .data
            .nodes
            .iter()
            .find(|n| !before_ids.contains(&n.id))
            .unwrap()
            .id;
        assert_eq!(
            body(&doc).graphs[0].data.presentation.nodes[&paired_id].position,
            [900., 410.]
        );
        let ids: BTreeSet<_> = body(&doc).graphs[0]
            .data
            .nodes
            .iter()
            .map(|n| n.id)
            .collect();
        let logical = f.action(
            f.graph_ref(),
            "blueprint.node_create",
            BTreeMap::from([(
                name("blueprint.node_kind"),
                SemanticValue::Text(kind.clone()),
            )]),
        );
        let before = f.copy();
        let applied = f.apply(logical).await;
        let after = f.copy();
        assert_complete_diff(f.asset, &applied.diff.changes, &before, &after);
        let doc = f.document();
        let logical_id = body(&doc).graphs[0]
            .data
            .nodes
            .iter()
            .find(|n| !ids.contains(&n.id))
            .unwrap()
            .id;
        assert!(
            !body(&doc).graphs[0]
                .data
                .presentation
                .nodes
                .contains_key(&logical_id)
        );
        let projected = f.editor();
        assert_eq!(
            projected.node(logical_id).unwrap().position,
            math::Vec2::ZERO
        );
        for args in [
            BTreeMap::from([
                (
                    name("blueprint.property_name"),
                    SemanticValue::Text("blueprint.value".into()),
                ),
                (name("blueprint.property_value"), SemanticValue::Number(12.)),
            ]),
            BTreeMap::from([
                (name("blueprint.position_x"), SemanticValue::Number(55.)),
                (name("blueprint.position_y"), SemanticValue::Number(65.)),
            ]),
        ] {
            let operation = if args.contains_key(&name("blueprint.property_name")) {
                "blueprint.property_set"
            } else {
                "blueprint.node_move"
            };
            let request = f.action(f.node_ref(existing), operation, args);
            f.apply(request).await;
            assert!(
                !body(&f.document()).graphs[0]
                    .data
                    .presentation
                    .nodes
                    .contains_key(&logical_id),
                "unrelated edit cannot persist projected default geometry"
            );
        }
        for coordinate in ["blueprint.position_x", "blueprint.position_y"] {
            let before = f.copy();
            let revision = f.session.revision();
            let history = f.session.history_state();
            let request = f.action(
                f.graph_ref(),
                "blueprint.node_create",
                BTreeMap::from([
                    (
                        name("blueprint.node_kind"),
                        SemanticValue::Text(kind.clone()),
                    ),
                    (name(coordinate), SemanticValue::Number(20.)),
                ]),
            );
            let command = f.project_request(f.edit_command(request));
            let result = f.session.execute(&command).await;
            assert_ne!(result.status, ProjectCommandStatus::Applied);
            assert!(result.diff.changes.is_empty());
            assert_eq!(f.copy(), before);
            assert_eq!(f.session.revision(), revision);
            assert_eq!(f.session.history_state(), history);
        }
        let reopened = f.save_reopen("organization-logic-only-project").await;
        assert!(
            !body(&reopened).graphs[0]
                .data
                .presentation
                .nodes
                .contains_key(&logical_id)
        );
        assert_eq!(
            body(&reopened).graphs[0].data.presentation.nodes[&paired_id].position,
            [900., 410.]
        );
    });
}

#[cfg(feature = "memory-first-authoring")]
mod accepted_benchmark {
    use super::*;
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        time::Instant,
    };
    #[derive(Default)]
    struct Calls {
        open: AtomicUsize,
        encode: AtomicUsize,
        apply: AtomicUsize,
        validate: AtomicUsize,
        snapshot: AtomicUsize,
    }
    impl Calls {
        fn reset(&self) {
            for c in [
                &self.open,
                &self.encode,
                &self.apply,
                &self.validate,
                &self.snapshot,
            ] {
                c.store(0, Ordering::SeqCst);
            }
        }
        fn json(&self) -> serde_json::Value {
            serde_json::json!({"open_working_state_calls":self.open.load(Ordering::SeqCst),"working_state_encode_calls":self.encode.load(Ordering::SeqCst),"full_apply_action_calls":self.apply.load(Ordering::SeqCst),"full_validate_calls":self.validate.load(Ordering::SeqCst),"full_snapshot_calls":self.snapshot.load(Ordering::SeqCst)})
        }
    }
    struct ObservedState {
        inner: Arc<dyn ProjectDomainWorkingState>,
        calls: Arc<Calls>,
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
            self.calls.encode.fetch_add(1, Ordering::SeqCst);
            self.inner.encode()
        }
        fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
            self.inner.referenced_assets()
        }
    }
    struct ObservedAdapter {
        inner: BlueprintProjectAdapter,
        calls: Arc<Calls>,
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
        fn working_state_schema(&self) -> Option<&str> {
            self.inner.working_state_schema()
        }
        fn open_working_state(
            &self,
            asset: db::AssetId,
            bytes: &[u8],
        ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
            self.calls.open.fetch_add(1, Ordering::SeqCst);
            self.inner.open_working_state(asset, bytes).map(|state| {
                state.map(|inner| {
                    Arc::new(ObservedState {
                        inner,
                        calls: self.calls.clone(),
                    }) as Arc<dyn ProjectDomainWorkingState>
                })
            })
        }
        fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
            self.calls.validate.fetch_add(1, Ordering::SeqCst);
            self.inner.validate_document(bytes)
        }
        fn apply_action(
            &self,
            asset: db::AssetId,
            bytes: &[u8],
            revision: u64,
            request: &SemanticActionRequest,
        ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
            self.calls.apply.fetch_add(1, Ordering::SeqCst);
            self.inner.apply_action(asset, bytes, revision, request)
        }
        fn query_snapshot_with_project(
            &self,
            project: db::ProjectId,
            asset: db::AssetId,
            bytes: &[u8],
            revision: u64,
        ) -> Result<SemanticSnapshot, ProjectCommandError> {
            self.calls.snapshot.fetch_add(1, Ordering::SeqCst);
            self.inner
                .query_snapshot_with_project(project, asset, bytes, revision)
        }
    }
    async fn accept(f: &mut Fixture, command: ProjectCommand) -> f64 {
        let request = ProjectSessionEditRequest {
            expected: f.session.edit_cursor(),
            command: f.project_request(command),
        };
        let start = Instant::now();
        let result = f.session.accept_in_session(&request).await;
        let ms = start.elapsed().as_secs_f64() * 1000.;
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            result.diagnostics
        );
        ms
    }
    fn stats(samples: &[f64]) -> serde_json::Value {
        let mut sorted = samples.to_vec();
        sorted.sort_by(f64::total_cmp);
        let median = (sorted[sorted.len() / 2 - 1] + sorted[sorted.len() / 2]) * 0.5;
        serde_json::json!({"samples_ms":samples,"min_ms":sorted[0],"median_ms":median,"max_ms":sorted[sorted.len()-1]})
    }
    #[test]
    #[ignore = "explicit local timing run; two observed samples, no P99 estimate"]
    fn benchmark_1000_and_legal_4096_node_scalar_move_and_undo_acceptance() {
        pollster::block_on(async {
            let mut rows = Vec::new();
            for count in [1000, 4096] {
                let mut ids = SequenceIdGenerator::new(98_000_000);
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
                let node = data.nodes[count / 2].id;
                definition.graphs.push(GraphDefinition {
                    id: graph,
                    name: "Benchmark".into(),
                    locals: vec![],
                    data,
                });
                definition.main_event_graph = Some(graph);
                assert_eq!(definition.graphs[0].data.nodes.len(), count);
                definition.validate(Default::default()).unwrap();
                let document = BlueprintProgramDocument::new(
                    BehaviorAttachment::from_inline(
                        ids.generate(),
                        EmbeddedBehavior {
                            definition,
                            slot: Default::default(),
                        },
                    ),
                    graph,
                );
                let calls = Arc::new(Calls::default());
                let adapter = ObservedAdapter {
                    inner: BlueprintProjectAdapter::new(),
                    calls: calls.clone(),
                };
                let schema = adapter.working_state_schema().map(str::to_owned);
                let mut f = Fixture::from_document(asset, document, Arc::new(adapter)).await;
                let warm = f.action(
                    f.node_ref(node),
                    "blueprint.property_set",
                    BTreeMap::from([
                        (
                            name("blueprint.property_name"),
                            SemanticValue::Text("blueprint.value".into()),
                        ),
                        (name("blueprint.property_value"), SemanticValue::Number(-1.)),
                    ]),
                );
                let command = f.edit_command(warm);
                accept(&mut f, command).await;
                accept(&mut f, ProjectCommand::Undo).await;
                calls.reset();
                let mut scalar = Vec::new();
                let mut movement = Vec::new();
                let mut undo = Vec::new();
                let mut lazy = Vec::new();
                for sample in 0..2 {
                    let request = f.action(
                        f.node_ref(node),
                        "blueprint.property_set",
                        BTreeMap::from([
                            (
                                name("blueprint.property_name"),
                                SemanticValue::Text("blueprint.value".into()),
                            ),
                            (
                                name("blueprint.property_value"),
                                SemanticValue::Number(sample as f64 + 1.),
                            ),
                        ]),
                    );
                    let command = f.edit_command(request);
                    scalar.push(accept(&mut f, command).await);
                    let request = f.action(
                        f.node_ref(node),
                        "blueprint.node_move",
                        BTreeMap::from([
                            (
                                name("blueprint.position_x"),
                                SemanticValue::Number(sample as f64 + 100.),
                            ),
                            (name("blueprint.position_y"), SemanticValue::Number(55.)),
                        ]),
                    );
                    let command = f.edit_command(request);
                    movement.push(accept(&mut f, command).await);
                    undo.push(accept(&mut f, ProjectCommand::Undo).await);
                    lazy.push(!f.copy().bytes.is_materialized());
                }
                let observed = calls.json();
                let typed = project_working_graph(&f.copy().bytes, f.target);
                if let Some(lease) = typed {
                    assert_eq!(lease.node(node).unwrap().property, NodeProperty::Float(2.));
                    assert_eq!(
                        lease.node_presentation(node).unwrap().position,
                        [count as f32 / 2., 8.]
                    );
                }
                let cursor = f.session.edit_cursor();
                let save = f.project_request(ProjectCommand::SaveAll);
                let saved = f.session.save_all_in_session(&save, cursor).await;
                assert_eq!(
                    saved.command.status,
                    ProjectCommandStatus::Applied,
                    "{:?}",
                    saved.command.diagnostics
                );
                let doc = f.document();
                assert_eq!(body(&doc).graphs[0].data.nodes.len(), count);
                assert_eq!(
                    body(&doc).graphs[0].data.nodes[count / 2].property,
                    NodeProperty::Float(2.)
                );
                assert_eq!(
                    body(&doc).graphs[0].data.presentation.nodes[&node].position,
                    [count as f32 / 2., 8.]
                );
                artifact(&format!("benchmark-{count}.bp"), &f.copy().bytes);
                let row = serde_json::json!({"nodes":count,"profile":"cargo test debug","samples_per_operation":2,"timed_scope":"accept_in_session only; fixture, warmup, assertion, save excluded","scalar":stats(&scalar),"move":stats(&movement),"undo":stats(&undo),"adapter_working_state_schema":schema,"observed_adapter_boundaries":observed,"lazy_after_each_undo":lazy,"private_internal_codec_counts":null,"codec_probe_limit":"existing counters are private cfg(test); boundary calls are separately instrumented"});
                println!("{}", serde_json::to_string(&row).unwrap());
                rows.push(row);
            }
            artifact(
                "accepted-timings.json",
                &serde_json::to_vec_pretty(&rows).unwrap(),
            );
        });
    }
}
