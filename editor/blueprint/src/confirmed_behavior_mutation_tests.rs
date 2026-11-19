use super::*;
use crate::behavior::{author_identity, definition_ref, member_ref};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDomainPrepareContext, ProjectEditCursor};
use std::collections::BTreeMap;
type Attachment = BehaviorAttachment<cell_project::ProjectDomainAssetReference, NoLocalTarget>;
fn text(v: &str) -> SemanticValue {
    SemanticValue::Text(v.into())
}
fn fields(
    values: impl IntoIterator<Item = (&'static str, SemanticValue)>,
) -> BTreeMap<SemanticName, SemanticValue> {
    values
        .into_iter()
        .map(|(k, v)| (k.parse().unwrap(), v))
        .collect()
}
struct Fixture {
    ids: SequenceIdGenerator,
    project: db::ProjectId,
    asset: db::AssetId,
    session: cell_project::ProjectEditSessionId,
    revision: u64,
    current: Option<Attachment>,
}
impl Fixture {
    fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(914_873_000);
        Self {
            project: ids.generate(),
            asset: ids.generate(),
            session: ids.generate(),
            ids,
            revision: 0,
            current: None,
        }
    }
    fn def(&self) -> &BlueprintDefinition {
        self.current.as_ref().unwrap().inline_definition().unwrap()
    }
    fn graph(&self) -> GraphTarget {
        GraphTarget::Definition {
            definition: self.def().id,
            graph: self.def().main_event_graph.unwrap(),
        }
    }
    fn request(
        &mut self,
        op: &str,
        target: SemanticRef,
        args: BTreeMap<SemanticName, SemanticValue>,
    ) -> (SemanticActionRequest, ProjectDomainPrepareContext) {
        let context = ProjectDomainPrepareContext::new(
            self.project,
            self.asset,
            self.ids.generate(),
            ProjectEditCursor {
                session: self.session,
                seq: self.revision,
            },
        );
        (
            SemanticActionRequest {
                request_id: self.ids.generate(),
                target,
                operation: op.parse().unwrap(),
                arguments: args,
                expected_revision: Some(self.revision),
                dry_run: false,
            },
            context,
        )
    }
    fn compare(
        &self,
        request: &SemanticActionRequest,
        context: &ProjectDomainPrepareContext,
    ) -> Result<Option<Attachment>, ProjectCommandError> {
        let descriptors = cell_project::ProjectDomainDescriptors::default();
        let original = author_identity::with_confirmed_behavior_ids(
            self.asset,
            self.revision,
            request,
            context,
            || {
                apply_attachment_request_with_sources(
                    self.asset.into_raw(),
                    self.revision,
                    self.current.as_ref(),
                    request,
                    &descriptors,
                    &StandaloneBehaviorHost,
                    Clone::clone,
                )
            },
        );
        let current = author_identity::with_confirmed_behavior_ids(
            self.asset,
            self.revision,
            request,
            context,
            || {
                mutate_attachment_request_with_sources(
                    self.asset.into_raw(),
                    self.revision,
                    self.current.as_ref(),
                    request,
                    &descriptors,
                    &StandaloneBehaviorHost,
                    Clone::clone,
                )
            },
        );
        assert_eq!(
            original.is_ok(),
            current.is_ok(),
            "acceptance differs for {}: old={:?} current={:?}",
            request.operation,
            original.as_ref().err(),
            current.as_ref().err()
        );
        if let (Ok(old), Ok(new)) = (&original, &current) {
            assert_eq!(
                serde_json::to_vec(&old.attachment).unwrap(),
                serde_json::to_vec(new).unwrap()
            );
        }
        current
    }
    fn step(&mut self, op: &str, target: SemanticRef, args: BTreeMap<SemanticName, SemanticValue>) {
        let (request, context) = self.request(op, target, args);
        let old = serde_json::to_vec(&self.current).unwrap();
        for wrong in 0..3 {
            let mut invalid = request.clone();
            match wrong {
                0 => invalid.target.kind = "not.current.kind".parse().unwrap(),
                1 => {
                    if let SemanticIdentity::DocumentPath { document, .. } =
                        &mut invalid.target.identity
                    {
                        *document = self.ids.generate::<db::AssetId>().into_raw();
                    }
                }
                _ => {
                    invalid.target = SemanticRef::document_path(
                        request.target.kind.clone(),
                        self.asset.into_raw(),
                        SemanticPath::new("behavior/missing").unwrap(),
                    )
                }
            }
            assert!(self.compare(&invalid, &context).is_err());
            assert_eq!(serde_json::to_vec(&self.current).unwrap(), old);
        }
        self.current = self.compare(&request, &context).unwrap();
        self.revision += 1;
    }
}
#[test]
fn target_only_mutation_matches_rich_snapshot_oracle_for_all_local_target_classes() {
    let mut f = Fixture::new();
    let doc = f.asset.into_raw();
    f.step("behavior.ensure", behavior_owner_ref(doc), fields([]));
    f.step(
        "behavior.variable_create",
        definition_ref(doc, f.def().id),
        fields([
            ("behavior.name", text("coefficient")),
            ("behavior.type", text("number")),
        ]),
    );
    let variable = f.def().variables[0].id;
    f.step(
        "behavior.variable_set",
        member_ref(doc, f.def().id, "variables", variable),
        fields([
            ("behavior.name", text("coefficient renamed")),
            ("behavior.type", text("number")),
        ]),
    );
    f.step(
        "behavior.binding_create",
        definition_ref(doc, f.def().id),
        fields([
            ("behavior.name", text("local endpoint")),
            ("behavior.kind", text("local_target")),
        ]),
    );
    let binding = f.def().bindings[0].id;
    f.step(
        "behavior.binding_remove",
        member_ref(doc, f.def().id, "bindings", binding),
        fields([]),
    );
    f.step(
        "behavior.local_create",
        graph_semantic_ref(doc, f.graph()),
        fields([
            ("behavior.name", text("counter")),
            ("behavior.type", text("number")),
            (
                "behavior.value",
                crate::behavior::author_value_semantic(&AuthorValue::Number(0.)),
            ),
        ]),
    );
    let GraphTarget::Definition { graph, .. } = f.graph();
    let local = f
        .def()
        .graphs
        .iter()
        .find(|g| g.id == graph)
        .unwrap()
        .locals[0]
        .id;
    f.step(
        "behavior.local_delete",
        crate::local_authoring::local_ref(doc, f.def().id, graph, local),
        fields([]),
    );
    f.step(
        "behavior.event_handler_ensure",
        behavior_owner_ref(doc),
        fields([("behavior.host_event", text("blueprint.ready"))]),
    );
    let handler = f.def().handlers[0].id;
    f.step(
        "behavior.handler_remove",
        member_ref(doc, f.def().id, "handlers", handler),
        fields([]),
    );
    let kind = BlueprintNodeRegistry::new()
        .definition(NodeTemplate::Float)
        .kind
        .to_string();
    f.step(
        "blueprint.node_create",
        graph_semantic_ref(doc, f.graph()),
        fields([("blueprint.node_kind", text(&kind))]),
    );
    let node = f
        .def()
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::Float)
        .unwrap()
        .id;
    f.step(
        "blueprint.property_set",
        node_semantic_ref(doc, f.graph(), node),
        fields([
            ("blueprint.property_name", text("blueprint.title")),
            ("blueprint.property_value", text("literal")),
        ]),
    );
    let pin = f
        .def()
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.id == node)
        .unwrap()
        .pins[0];
    f.step(
        "blueprint.pin_disconnect",
        pin_semantic_ref(doc, f.graph(), node, pin),
        fields([]),
    );
    // A live member with the wrong operation has no matching affordance.
    let (mut denied, context) = f.request(
        "behavior.variable_delete",
        node_semantic_ref(doc, f.graph(), node),
        fields([]),
    );
    assert!(f.compare(&denied, &context).is_err());
    denied.target = behavior_owner_ref(doc);
    assert!(f.compare(&denied, &context).is_err());
    f.step(
        "behavior.remove",
        attachment_ref(doc, f.current.as_ref().unwrap().slot_id),
        fields([]),
    );
    assert!(f.current.is_none());
}
#[test]
fn author_environment_cache_hit_keeps_original_resident_reservation() {
    #[derive(Default)]
    struct Budget {
        resident: u64,
    }
    impl cell_project::ProjectDomainPreparationBudget for Budget {
        fn reserve(&mut self, _: u64, _: u64, resident: u64) -> Result<(), ProjectCommandError> {
            self.resident += resident;
            Ok(())
        }
    }
    let mut first = Budget::default();
    crate::behavior::prepare_authoring_environment(&mut first).unwrap();
    assert!(first.resident > 0);
    let mut next = Budget::default();
    crate::behavior::prepare_authoring_environment(&mut next).unwrap();
    assert!(next.resident > 0);
}

#[test]
fn target_signature_candidate_reuses_original_choices_and_pin_kernel_without_definition_clone() {
    let mut f = Fixture::new();
    let doc = f.asset.into_raw();
    f.step("behavior.ensure", behavior_owner_ref(doc), fields([]));
    f.step(
        "behavior.variable_create",
        definition_ref(doc, f.def().id),
        fields([
            ("behavior.name", text("sample")),
            ("behavior.type", text("number")),
        ]),
    );
    let mut source = f.def().clone();
    let GraphTarget::Definition { graph, .. } = f.graph();
    let id = f.ids.generate();
    source
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .push_node(NodeData::new(id, NodeTemplate::GetVariable), [0., 0.]);
    let value = SemanticValue::Reference(Box::new(member_ref(
        doc,
        source.id,
        "variables",
        source.variables[0].id,
    )));
    let (request, context) = f.request(
        "blueprint.property_set",
        node_semantic_ref(doc, f.graph(), id),
        fields([
            ("blueprint.property_name", text("blueprint.symbol")),
            ("blueprint.property_value", value.clone()),
        ]),
    );
    let apply = |atomic| {
        author_identity::with_confirmed_behavior_ids(
            f.asset,
            f.revision,
            &request,
            &context,
            || {
                let mut candidate = source.clone();
                let capture = DefinitionWorkCapture::start();
                if atomic {
                    crate::author_signature::apply_typed_node_property(
                        doc,
                        &mut candidate,
                        graph,
                        id,
                        "blueprint.symbol",
                        &value,
                        &[],
                    )?;
                } else {
                    crate::author_signature::apply_typed_node_property_in_candidate(
                        doc,
                        &mut candidate,
                        graph,
                        id,
                        "blueprint.symbol",
                        &value,
                        &[],
                    )?;
                }
                capture.stop();
                candidate
                    .validate(Default::default())
                    .map_err(|e| fail(e.to_string()))?;
                Ok((candidate, capture.snapshot().full_clone_calls))
            },
        )
        .unwrap()
    };
    let (atomic, old_clones) = apply(true);
    let (local, new_clones) = apply(false);
    assert_eq!(atomic, local);
    assert!(old_clones > 0);
    assert_eq!(new_clones, 0);
}

#[test]
fn library_candidate_install_matches_atomic_plan_for_builtin_and_wasm_contracts() {
    use crate::function_library::{
        CallableIdentity, ExactCallableRef, ImplementationRef, LibrarySpec, LibraryTarget,
        SCALAR_WASM_PROFILE,
    };
    let mut f = Fixture::new();
    let doc = f.asset.into_raw();
    f.step("behavior.ensure", behavior_owner_ref(doc), fields([]));
    let library: LibrarySpec = serde_json::from_str(include_str!(
        "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    for wasm in [false, true] {
        let mut library = library.clone();
        if wasm {
            library.functions[0].call_kind = crate::function_library::CallableKind::Task;
        }
        let reference = ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id: "lerp".into(),
                contract_version: "1.0.0".into(),
                contract_digest: cell_blueprint_function::contract_digest(&library, "lerp")
                    .unwrap(),
            },
            implementation: if wasm {
                ImplementationRef::Wasm {
                    package_digest: format!("sha256:{}", "b".repeat(64)),
                    module_digest: format!("sha256:{}", "c".repeat(64)),
                    entry_key: 1,
                    abi_version: 1,
                    profile: SCALAR_WASM_PROFILE.into(),
                }
            } else {
                ImplementationRef::Builtin {
                    implementation_release: "author-oracle".into(),
                    targets: vec![LibraryTarget::Native, LibraryTarget::Web],
                }
            },
        };
        let (request, context) = f.request(
            "blueprint.library_call_create",
            graph_semantic_ref(doc, f.graph()),
            fields([
                (
                    "blueprint.library_spec",
                    text(&serde_json::to_string(&library).unwrap()),
                ),
                (
                    "blueprint.callable_ref",
                    text(&serde_json::to_string(&reference).unwrap()),
                ),
                ("blueprint.position_x", SemanticValue::Number(40.)),
                ("blueprint.position_y", SemanticValue::Number(80.)),
            ]),
        );
        let source = f.def().clone();
        let GraphTarget::Definition { graph, .. } = f.graph();
        let apply = |atomic| {
            author_identity::with_confirmed_behavior_ids(f.asset,f.revision,&request,&context,||{
            let birth=crate::program_adapter::incremental::node_insert::NodeCreateBirth::from_context(&context);
            let mut candidate=source.clone();let capture=DefinitionWorkCapture::start();
            if atomic{crate::function_library::create_confirmed(&mut candidate,graph,&request,&birth)?;}
            else{crate::function_library::create_confirmed_in_candidate(&mut candidate,graph,&request,&birth)?;}
            capture.stop();Ok((candidate,capture.snapshot().full_clone_calls))
        }).unwrap()
        };
        let (atomic, old_clones) = apply(true);
        let (local, new_clones) = apply(false);
        assert_eq!(atomic, local);
        assert!(old_clones > 0);
        assert_eq!(new_clones, 0);
    }
}
