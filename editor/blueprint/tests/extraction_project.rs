//! Formal ProjectSession acceptance. Production code belongs to the main worker.
#[path = "support/current.rs"]
mod current;
use current::fixture_source;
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
use blueprint_definition::{FunctionPurity, InterfaceVisibility};
use blueprint_editor::organization::OrganizationOperation;
use support::*;

fn extraction_arguments(
    f: &Fixture,
    nodes: &[NodeId],
    task: bool,
    pure: bool,
) -> BTreeMap<SemanticName, SemanticValue> {
    BTreeMap::from([
        (
            name("behavior.nodes"),
            SemanticValue::List(
                nodes
                    .iter()
                    .map(|id| SemanticValue::Reference(Box::new(f.node_ref(*id))))
                    .collect(),
            ),
        ),
        (
            name("behavior.name"),
            SemanticValue::Text("Extracted".into()),
        ),
        (name("behavior.task"), SemanticValue::Bool(task)),
        (name("behavior.pure"), SemanticValue::Bool(pure)),
    ])
}
fn execute_program(f: &Fixture, doc: &BlueprintProgramDocument) -> Vec<String> {
    use blueprint::*;
    let mut ids = SystemIdGenerator;
    let owner = SourceOwner {
        project: f.session.state().catalog.project_id.into_raw(),
        resource: f.asset.into_raw(),
        definition: body(doc).id,
    };
    let program = Arc::new(
        compile_definition(CompileDefinitionInput {
            library_catalog: &[],
            owner,
            definition: body(doc),
            source: fixture_source(owner),
            imports: &BTreeMap::new(),
            required_bindings: &BTreeMap::new(),
            host_specs: &builtin_operation_specs(),
            module: CompileModuleKind::Blueprint {
                main_graph: doc.main_graph,
            },
        })
        .unwrap(),
    );
    let run = ids.generate();
    let owner = OwnerHandle {
        run,
        owner: ids.generate(),
        generation: 1,
    };
    let scope = InvocationScope {
        run,
        owner,
        instance: InstanceHandle {
            owner,
            instance: ids.generate(),
            generation: 1,
        },
        invocation: ids.generate(),
        task: ids.generate(),
    };
    let mut invocation = ProgramInvocation::new(
        program.clone(),
        program.startup[0],
        scope,
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut host = Messages::default();
    for _ in 0..20 {
        match invocation.step(&mut host, 4096).state {
            InvocationState::Completed(_) => return host.0,
            InvocationState::Suspended(Suspension::Delay(_)) => {
                host.0.push("delay".into());
                invocation.resume(ResumePayload::DelayElapsed).unwrap();
            }
            InvocationState::Yielded => {}
            other => panic!("extraction execution failed: {other:?}"),
        }
    }
    panic!("execution did not complete")
}
#[derive(Default)]
struct Messages(Vec<String>);
impl blueprint::Host for Messages {
    fn variable_get(
        &mut self,
        _: &blueprint::InvocationScope,
        _: VariableId,
    ) -> Result<blueprint::Value, String> {
        Err("unused variable".into())
    }
    fn variable_set(
        &mut self,
        _: &blueprint::InvocationScope,
        _: VariableId,
        _: blueprint::Value,
    ) -> Result<(), String> {
        Err("unused variable".into())
    }
    fn self_value(
        &mut self,
        scope: &blueprint::InvocationScope,
    ) -> Result<blueprint::Value, String> {
        Ok(blueprint::Value::Handle(
            blueprint::RuntimeHandle::Instance(scope.instance),
        ))
    }
    fn operation_spec(&self, op: blueprint::HostOperation) -> Option<blueprint::HostOperationSpec> {
        blueprint::builtin_operation_specs()
            .into_iter()
            .find(|s| s.operation == op)
    }
    fn state_epoch(&self, _: &blueprint::InvocationScope) -> u64 {
        0
    }
    fn query(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        _: blueprint::HostOperation,
        _: blueprint::HostValues,
    ) -> Result<blueprint::HostValues, String> {
        Err("unused query".into())
    }
    fn command(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        _: blueprint::HostOperation,
        _: blueprint::HostValues,
    ) -> Result<blueprint::HostValues, String> {
        Err("unused command".into())
    }
    fn begin_task(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        _: blueprint::HostOperation,
        _: blueprint::HostValues,
    ) -> Result<blueprint::HostTaskHandle, String> {
        Err("unused task".into())
    }
    fn publish_messages(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        m: Vec<blueprint::RuntimeMessage>,
    ) -> Result<(), String> {
        self.0
            .extend(m.into_iter().map(|m| format!("{:?}:{}", m.channel, m.text)));
        Ok(())
    }
}

#[test]
fn extraction_from_collapsed_members_is_one_atomic_project_command_with_complete_diff_and_history()
{
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let original = f.document();
        let selected: Vec<_> = body(&original).graphs[0]
            .data
            .nodes
            .iter()
            .filter(|n| matches!(n.template, NodeTemplate::Float | NodeTemplate::Add))
            .map(|n| n.id)
            .collect();
        let group = f.ids.generate();
        let op = OrganizationOperation::Collapse {
            group: CollapsedGroup {
                id: group,
                title: "Math".into(),
                members: selected.clone(),
                parent: None,
                position: [100., 100.],
                size: [250., 120.],
            },
        };
        let collapse = f.action(
            f.graph_ref(),
            "blueprint.organize",
            BTreeMap::from([(
                name("blueprint.organization"),
                op.to_semantic_value().unwrap(),
            )]),
        );
        f.apply(collapse).await;
        let before = f.copy();
        let before_doc = f.document();
        let members = body(&before_doc).graphs[0].data.presentation.groups[&group]
            .members
            .clone();
        let args = extraction_arguments(&f, &members, false, true);
        let request = f.action(f.graph_ref(), "behavior.function_extract", args);
        assert_gui_request(
            &f,
            &request,
            BlueprintEditKind::ExtractFunction {
                nodes: members.clone(),
                name: "Extracted".into(),
                task: false,
                pure: true,
            },
        );
        let history = f.session.history_state().undo_len;
        let revision = f.session.revision();
        let request = f.project_request(f.edit_command(request));
        let prepared = f.session.prepare_command(&request).await.unwrap();
        assert_eq!(f.copy(), before);
        assert_eq!(f.session.revision(), revision);
        assert_eq!(f.session.history_state().undo_len, history);
        let planned_changes = prepared.changes().to_vec();
        let applied = f.session.apply_prepared(prepared).await;
        assert_eq!(
            applied.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            applied.diagnostics
        );
        assert_eq!(applied.diff.changes, planned_changes);
        assert_eq!(f.session.revision(), revision.next().unwrap());
        assert_eq!(f.session.history_state().undo_len, history + 1);
        let after = f.copy();
        let after_doc = f.document();
        assert_complete_diff(f.asset, &applied.diff.changes, &before, &after);
        let def = body(&after_doc);
        assert_eq!(def.graphs.len(), body(&before_doc).graphs.len() + 1);
        assert_eq!(def.interfaces.len(), body(&before_doc).interfaces.len() + 1);
        let interface = def
            .interfaces
            .iter()
            .find(|i| i.name == "Extracted")
            .unwrap();
        assert_eq!(interface.kind, InterfaceKind::Function);
        assert_eq!(interface.purity, FunctionPurity::Pure);
        assert_eq!(interface.visibility, InterfaceVisibility::Private);
        let target = GraphTarget::Definition {
            definition: def.id,
            graph: interface.graph.unwrap(),
        };
        let semantic = applied
            .diff
            .changes
            .iter()
            .find_map(|c| {
                if let ProjectChange::Semantic { diff, .. } = c {
                    Some(diff)
                } else {
                    None
                }
            })
            .unwrap();
        for id in &members {
            let n = body(&before_doc).graphs[0]
                .data
                .nodes
                .iter()
                .find(|n| n.id == *id)
                .unwrap();
            assert_eq!(
                def.graph(interface.graph.unwrap())
                    .unwrap()
                    .nodes
                    .iter()
                    .find(|m| m.id == *id)
                    .unwrap(),
                n
            );
            assert!(
                !def.graph(before_doc.main_graph)
                    .unwrap()
                    .nodes
                    .iter()
                    .any(|m| m.id == *id)
            );
            assert!(semantic.changes.iter().any(
                |c| matches!(c,SemanticChange::NodeRemoved { target } if target==&f.node_ref(*id))
            ));
            let moved = node_semantic_ref(f.asset.into_raw(), target, *id);
            assert!(
                semantic.changes.iter().any(
                    |c| matches!(c,SemanticChange::NodeAdded { node } if node.reference==moved)
                )
            );
            for p in &n.pins {
                let old = pin_semantic_ref(f.asset.into_raw(), f.target, *id, *p);
                let new = pin_semantic_ref(f.asset.into_raw(), target, *id, *p);
                assert!(
                    semantic.changes.iter().any(
                        |c| matches!(c,SemanticChange::NodeRemoved { target } if target==&old)
                    )
                );
                assert!(semantic.changes.iter().any(
                    |c| matches!(c,SemanticChange::NodeAdded { node } if node.reference==new)
                ));
            }
        }
        assert_eq!(before_doc.attachment.slot, after_doc.attachment.slot);
        assert_eq!(
            execute_program(&f, &before_doc),
            execute_program(&f, &after_doc)
        );
        let undo = f.execute(ProjectCommand::Undo).await;
        assert_eq!(f.copy(), before);
        assert_complete_diff(f.asset, &undo.diff.changes, &after, &before);
        let redo = f.execute(ProjectCommand::Redo).await;
        assert_eq!(f.copy(), after);
        assert_complete_diff(f.asset, &redo.diff.changes, &before, &after);
        f.save_reopen("extraction-project").await;
    });
}

#[test]
fn rejected_extraction_preserves_preexisting_history_revisions_and_exact_author_document() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let selected: Vec<_> = body(&f.document()).graphs[0]
            .data
            .nodes
            .iter()
            .filter(|n| n.template == NodeTemplate::Float)
            .map(|n| n.id)
            .collect();
        let move_request = f.action(
            f.node_ref(selected[0]),
            "blueprint.node_move",
            BTreeMap::from([
                (name("blueprint.position_x"), SemanticValue::Number(75.)),
                (name("blueprint.position_y"), SemanticValue::Number(90.)),
            ]),
        );
        f.apply(move_request).await;
        let args = extraction_arguments(&f, &selected, false, true);
        let mut foreign = args.clone();
        foreign.insert(
            name("behavior.nodes"),
            SemanticValue::List(vec![SemanticValue::Reference(Box::new(node_semantic_ref(
                SystemIdGenerator.generate::<db::AssetId>().into_raw(),
                f.target,
                selected[0],
            )))]),
        );
        for (target, args) in [
            (f.graph_ref(), extraction_arguments(&f, &[], false, true)),
            (
                f.graph_ref(),
                extraction_arguments(&f, &[selected[0], selected[0]], false, true),
            ),
            (
                f.graph_ref(),
                extraction_arguments(&f, &[SystemIdGenerator.generate()], false, true),
            ),
            (f.graph_ref(), foreign),
            (
                graph_semantic_ref(
                    SystemIdGenerator.generate::<db::AssetId>().into_raw(),
                    f.target,
                ),
                args.clone(),
            ),
            (
                f.graph_ref(),
                extraction_arguments(&f, &selected, true, true),
            ),
        ] {
            let before = f.copy();
            let history = f.session.history_state();
            let revision = f.session.revision();
            let request = f.action(target, "behavior.function_extract", args);
            let command = f.project_request(f.edit_command(request));
            let result = f.session.execute(&command).await;
            assert_ne!(result.status, ProjectCommandStatus::Applied);
            assert!(!result.diagnostics.is_empty());
            assert!(result.diff.changes.is_empty());
            assert_eq!(f.copy(), before);
            assert_eq!(f.session.history_state(), history);
            assert_eq!(f.session.revision(), revision);
        }
        assert_eq!(f.session.history_state().undo_len, 1);
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(
            body(&f.document()).graphs[0].data.presentation.nodes[&selected[0]].position,
            [30., 90.]
        );
    });
}

#[test]
fn extraction_prepared_before_another_command_conflicts_without_partial_publication() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let selected: Vec<_> = body(&f.document()).graphs[0]
            .data
            .nodes
            .iter()
            .filter(|n| matches!(n.template, NodeTemplate::Float | NodeTemplate::Add))
            .map(|n| n.id)
            .collect();
        let args = extraction_arguments(&f, &selected, false, true);
        let request = f.action(f.graph_ref(), "behavior.function_extract", args);
        let command = f.project_request(f.edit_command(request));
        let prepared = f.session.prepare_command(&command).await.unwrap();
        let edit = f.action(
            f.node_ref(selected[0]),
            "blueprint.property_set",
            BTreeMap::from([
                (
                    name("blueprint.property_name"),
                    SemanticValue::Text("blueprint.value".into()),
                ),
                (name("blueprint.property_value"), SemanticValue::Number(8.)),
            ]),
        );
        f.apply(edit).await;
        let before = f.copy();
        let revision = f.session.revision();
        let history = f.session.history_state();
        let rejected = f.session.apply_prepared(prepared).await;
        assert_eq!(rejected.status, ProjectCommandStatus::Conflict);
        assert_eq!(f.copy(), before);
        assert_eq!(f.session.revision(), revision);
        assert_eq!(f.session.history_state(), history);
        assert!(body(&f.document()).interfaces.is_empty());
    });
}

fn add_author_node(
    doc: &mut BlueprintProgramDocument,
    template: NodeTemplate,
    property: NodeProperty,
) -> NodeId {
    let graph = doc.main_graph;
    let def = body_mut(doc);
    let node = NodeData::new(SystemIdGenerator.generate(), template);
    let id = node.id;
    def.graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .push_node(node, [500., -100.]);
    if template.has_dynamic_signature() {
        author_signature::configure_node(
            def,
            graph,
            id,
            property,
            &blueprint::builtin_operation_specs(),
        )
        .unwrap();
    } else {
        def.graphs
            .iter_mut()
            .find(|g| g.id == graph)
            .unwrap()
            .data
            .nodes
            .iter_mut()
            .find(|n| n.id == id)
            .unwrap()
            .property = property;
    }
    id
}
fn wire_author(
    doc: &mut BlueprintProgramDocument,
    from: NodeId,
    out: &str,
    to: NodeId,
    input: &str,
) {
    let graph = doc.main_graph;
    let e = ConnectionData {
        from_node: from,
        from_pin: pin(body(doc), graph, from, out),
        to_node: to,
        to_pin: pin(body(doc), graph, to, input),
    };
    body_mut(doc)
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .connections
        .push(e);
}
fn replace_ready_successor(doc: &mut BlueprintProgramDocument, next: NodeId) -> (NodeId, NodeId) {
    let def = body(doc);
    let graph = def.graph(doc.main_graph).unwrap();
    let begin = graph
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::BeginPlay)
        .unwrap()
        .id;
    let print = graph
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::PrintString)
        .unwrap()
        .id;
    body_mut(doc).graphs[0]
        .data
        .connections
        .retain(|e| e.from_node != begin);
    wire_author(doc, begin, "then", next, "exec");
    (begin, print)
}

#[test]
fn task_extraction_command_preserves_wait_execution_and_undo_redo_save_reopen() {
    pollster::block_on(async {
        let base = Fixture::new().await;
        let asset = base.asset;
        let mut doc = base.document();
        let delay = add_author_node(&mut doc, NodeTemplate::Delay, NodeProperty::Duration(0.25));
        let (_, print) = replace_ready_successor(&mut doc, delay);
        wire_author(&mut doc, delay, "completed", print, "exec");
        let mut f =
            Fixture::from_document(asset, doc, Arc::new(BlueprintProjectAdapter::new())).await;
        let before = f.copy();
        let before_doc = f.document();
        let selected = vec![delay, print];
        let args = extraction_arguments(&f, &selected, true, false);
        let request = f.action(f.graph_ref(), "behavior.function_extract", args);
        assert_gui_request(
            &f,
            &request,
            BlueprintEditKind::ExtractFunction {
                nodes: selected,
                name: "Extracted".into(),
                task: true,
                pure: false,
            },
        );
        let history = f.session.history_state().undo_len;
        let applied = f.apply(request).await;
        let after = f.copy();
        let after_doc = f.document();
        assert_eq!(f.session.history_state().undo_len, history + 1);
        assert_complete_diff(f.asset, &applied.diff.changes, &before, &after);
        let i = body(&after_doc)
            .interfaces
            .iter()
            .find(|i| i.name == "Extracted")
            .unwrap();
        assert_eq!(i.kind, InterfaceKind::Task);
        assert_eq!(i.purity, FunctionPurity::Impure);
        let old = execute_program(&f, &before_doc);
        let new = execute_program(&f, &after_doc);
        assert_eq!(old, new);
        assert_eq!(new[0], "delay");
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(f.copy(), before);
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(f.copy(), after);
        f.save_reopen("extraction-task-project").await;
    });
}

#[test]
fn semantic_wait_multiple_entry_crossing_cycle_and_local_write_rejections_keep_history() {
    pollster::block_on(async {
        for case in ["wait", "multiple-entry", "crossing-cycle", "local-write"] {
            let base = Fixture::new().await;
            let asset = base.asset;
            let mut doc = base.document();
            let selected;
            let diagnostic;
            if case == "wait" {
                let delay =
                    add_author_node(&mut doc, NodeTemplate::Delay, NodeProperty::Duration(0.25));
                let (_, print) = replace_ready_successor(&mut doc, delay);
                wire_author(&mut doc, delay, "completed", print, "exec");
                selected = vec![delay, print];
                diagnostic = "RequiresTask";
            } else if case == "local-write" {
                let local = SystemIdGenerator.generate();
                body_mut(&mut doc).graphs[0]
                    .locals
                    .push(LocalVariableDeclaration {
                        id: local,
                        name: "Captured".into(),
                        data_type: PinType::Number,
                        default: AuthorValue::Number(0.),
                    });
                let write = add_author_node(
                    &mut doc,
                    NodeTemplate::SetLocal,
                    NodeProperty::Local(Some(local)),
                );
                let (_, print) = replace_ready_successor(&mut doc, write);
                wire_author(&mut doc, write, "then", print, "exec");
                let value = body(&doc).graphs[0]
                    .data
                    .nodes
                    .iter()
                    .find(|n| n.template == NodeTemplate::Float)
                    .unwrap()
                    .id;
                wire_author(&mut doc, value, "value", write, "value");
                selected = vec![write];
                diagnostic = "LocalCapture";
            } else {
                let branch =
                    add_author_node(&mut doc, NodeTemplate::Branch, NodeProperty::Boolean(true));
                let other = add_author_node(
                    &mut doc,
                    NodeTemplate::PrintString,
                    NodeProperty::PrintString(Default::default()),
                );
                let (_, print) = replace_ready_successor(&mut doc, branch);
                wire_author(&mut doc, branch, "true", print, "exec");
                wire_author(&mut doc, branch, "false", other, "exec");
                if case == "crossing-cycle" {
                    wire_author(&mut doc, other, "then", branch, "exec");
                    selected = vec![branch, print];
                } else {
                    selected = vec![print, other];
                }
                diagnostic = "ControlBoundary";
            }
            let mut f =
                Fixture::from_document(asset, doc, Arc::new(BlueprintProjectAdapter::new())).await;
            let value = body(&f.document()).graphs[0]
                .data
                .nodes
                .iter()
                .find(|n| n.template == NodeTemplate::Float)
                .unwrap()
                .id;
            let edit = f.action(
                f.node_ref(value),
                "blueprint.property_set",
                BTreeMap::from([
                    (
                        name("blueprint.property_name"),
                        SemanticValue::Text("blueprint.value".into()),
                    ),
                    (name("blueprint.property_value"), SemanticValue::Number(9.)),
                ]),
            );
            f.apply(edit).await;
            let before = f.copy();
            let history = f.session.history_state();
            let revision = f.session.revision();
            let args = extraction_arguments(&f, &selected, false, false);
            let request = f.action(f.graph_ref(), "behavior.function_extract", args);
            let command = f.project_request(f.edit_command(request));
            let rejected = f.session.execute(&command).await;
            assert_ne!(rejected.status, ProjectCommandStatus::Applied, "{case}");
            assert!(
                format!("{:?}", rejected.diagnostics).contains(diagnostic),
                "{case}: {:?}",
                rejected.diagnostics
            );
            assert!(rejected.diff.changes.is_empty());
            assert_eq!(f.copy(), before, "{case}");
            assert_eq!(f.session.history_state(), history, "{case}");
            assert_eq!(f.session.revision(), revision, "{case}");
            f.execute(ProjectCommand::Undo).await;
            assert_eq!(
                body(&f.document()).graphs[0]
                    .data
                    .nodes
                    .iter()
                    .find(|n| n.id == value)
                    .unwrap()
                    .property,
                NodeProperty::Float(3.)
            );
        }
    });
}
