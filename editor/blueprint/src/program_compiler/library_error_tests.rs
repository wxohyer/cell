//! Author Definition/catalog -> compiler -> shared Core branch proof.
#[path = "../../../../blueprint_function_wasm/tests/common/mod.rs"]
mod c3_package_fixture;
use super::*;
use blueprint_definition::function_library::*;
use blueprint_definition::{LibraryErrorMode, library_error_port_id};
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

struct Fixture {
    ids: SequenceIdGenerator,
    definition: BlueprintDefinition,
    graph: GraphId,
    call: NodeId,
    catalog: crate::LibraryCatalogEntry,
    owner: SourceOwner,
}
impl Fixture {
    fn new(mode: LibraryErrorMode) -> Self {
        Self::new_with_sync(mode, false)
    }
    fn sync_capture() -> Self {
        Self::new_with_sync(LibraryErrorMode::CaptureBusiness, true)
    }
    fn new_with_sync(mode: LibraryErrorMode, sync: bool) -> Self {
        let mut ids = SequenceIdGenerator::new(96_200_000);
        let asset: db::AssetId = ids.generate();
        let project: db::ProjectId = ids.generate();
        let document = crate::decode_program(
            &crate::BlueprintProjectAdapter::new()
                .create_document(asset)
                .unwrap(),
        )
        .unwrap();
        let mut definition = document.attachment.inline_definition().unwrap().clone();
        let graph = document.main_graph;
        let entry = definition.handlers[0].entry;
        let mut library: LibrarySpec = serde_json::from_str(include_str!(
            "../../../../blueprint_definition/fixtures/function_library/scalar-library.json"
        ))
        .unwrap();
        library.functions[0].call_kind = if sync {
            CallableKind::Function
        } else {
            CallableKind::Task
        };
        if sync {
            library.functions[0].inputs.truncate(1);
        }
        library.functions[0].errors.push(CallableErrorSpec {
            code: "org.example.math.range".into(),
            name: "Range".into(),
            description: "A declared compute failure".into(),
            retryable: false,
        });
        let reference = ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id: "lerp".into(),
                contract_version: "1.0.0".into(),
                contract_digest: format!("sha256:{}", "a".repeat(64)),
            },
            implementation: if sync {
                ImplementationRef::Wasm {
                    package_digest: format!("sha256:{}", "b".repeat(64)),
                    module_digest: format!("sha256:{}", "c".repeat(64)),
                    abi_version: 1,
                    profile: SYNC_NUMBER_ERRORS_WASM_PROFILE.into(),
                    entry_key: 0,
                }
            } else {
                ImplementationRef::Builtin {
                    implementation_release: "m6a-compiler-task".into(),
                    targets: vec![LibraryTarget::Native, LibraryTarget::Web],
                }
            },
        };
        let catalog = crate::LibraryCatalogEntry {
            library: Arc::new(library),
            reference,
            package_source: sync.then(|| blueprint_definition::LibraryPackageSource {
                project: project.into_raw(),
                asset: ids.generate::<db::AssetId>().into_raw(),
                revision: ids.generate::<db::AssetRevisionId>().into_raw(),
            }),
        };
        let call = crate::function_library::create_call(
            &mut definition,
            graph,
            catalog.clone(),
            [200., 0.],
        )
        .unwrap();
        let index = definition
            .graphs
            .iter()
            .position(|g| g.id == graph)
            .unwrap();
        let node = definition.graphs[index]
            .data
            .nodes
            .iter_mut()
            .find(|n| n.id == call)
            .unwrap();
        let NodeProperty::LibraryCall(property) = &mut node.property else {
            unreachable!()
        };
        property.error_mode = mode;
        let owner = SourceOwner {
            project: project.into_raw(),
            resource: asset.into_raw(),
            definition: definition.id,
        };
        let mut fixture = Self {
            ids,
            definition,
            graph,
            call,
            catalog,
            owner,
        };
        fixture.refresh(call);
        fixture.connect(entry, "then", call, "exec");
        fixture
    }
    fn graph_mut(&mut self) -> &mut GraphData {
        &mut self
            .definition
            .graphs
            .iter_mut()
            .find(|g| g.id == self.graph)
            .unwrap()
            .data
    }
    fn node(&self, id: NodeId) -> &NodeData {
        self.definition
            .graph(self.graph)
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap()
    }
    fn refresh(&mut self, id: NodeId) {
        let mut node = self.node(id).clone();
        node.dynamic_pins = node_signature(&self.definition, self.graph, &node, &[]).unwrap();
        let namespace = NamespacedIdGenerator::new(*id.as_raw());
        node.pins = node
            .dynamic_pins
            .iter()
            .map(|p| namespace.derive(format!("pin/{}", p.id)))
            .collect();
        *self
            .graph_mut()
            .nodes
            .iter_mut()
            .find(|n| n.id == id)
            .unwrap() = node;
    }
    fn pin(&self, id: NodeId, key: &str) -> crate::BlueprintPinId {
        let node = self.node(id);
        let index = (0..node.pin_count())
            .find(|i| node.pin(*i).unwrap().id.as_ref() == key)
            .unwrap_or_else(|| panic!("missing {key} on {:?}", node.template));
        node.pins[index]
    }
    fn connect(&mut self, from: NodeId, output: &str, to: NodeId, input: &str) {
        let edge = ConnectionData {
            from_node: from,
            from_pin: self.pin(from, output),
            to_node: to,
            to_pin: self.pin(to, input),
        };
        self.graph_mut().connections.push(edge);
    }
    fn plain(&mut self, template: NodeTemplate) -> NodeId {
        let id = self.ids.generate();
        self.graph_mut().nodes.push(NodeData::new(id, template));
        id
    }
    fn sink(&mut self, ty: PinType) -> NodeId {
        let variable = self.ids.generate();
        self.definition.variables.push(VariableDeclaration {
            id: variable,
            name: format!("sink-{variable}"),
            data_type: ty,
            default: match ty {
                PinType::Number => AuthorValue::Number(0.),
                PinType::String => AuthorValue::String(String::new()),
                _ => unreachable!(),
            },
        });
        let id = self.plain(NodeTemplate::SetVariable);
        self.graph_mut()
            .nodes
            .iter_mut()
            .find(|n| n.id == id)
            .unwrap()
            .property = NodeProperty::Variable(Some(variable));
        self.refresh(id);
        id
    }
    fn second_entry(&mut self) -> NodeId {
        let id = self.plain(NodeTemplate::BeginPlay);
        let event = self.ids.generate();
        self.definition.events.push(EventDeclaration {
            id: event,
            name: "other".into(),
            parameters: vec![],
            host_event: Some("test.other".into()),
            entry: Some(id),
        });
        self.definition.handlers.push(EventHandlerDeclaration {
            id: self.ids.generate(),
            event,
            graph: self.graph,
            entry: id,
            target: None,
            host_event: "test.other".into(),
        });
        self.refresh(id);
        id
    }
    fn result_key(&self) -> String {
        derive_port_id(
            self.catalog.library.namespace,
            "lerp",
            CallablePortRole::Output,
            "result",
        )
        .unwrap()
        .to_string()
    }
    fn output_task(&mut self) -> (ExportId, PortId) {
        // Replace only the fixture's entry declaration, keeping its real author
        // graph/call. The same BeginPlay becomes an explicit Task entry.
        self.definition.events.clear();
        self.definition.handlers.clear();
        let main = self.ids.generate();
        self.definition.graphs.push(GraphDefinition {
            id: main,
            name: "main".into(),
            locals: vec![],
            data: GraphData::default(),
        });
        self.definition.main_event_graph = Some(main);
        let export = self.ids.generate();
        let output = self.ids.generate();
        self.definition.interfaces.push(InterfaceDeclaration {
            id: export,
            name: "captured result".into(),
            kind: InterfaceKind::Task,
            purity: FunctionPurity::Impure,
            visibility: InterfaceVisibility::Private,
            inputs: vec![],
            outputs: vec![PortDeclaration {
                id: output,
                name: "answer".into(),
                data_type: PinType::Number,
            }],
            graph: Some(self.graph),
            variable: None,
            event: None,
        });
        (export, output)
    }
    fn return_node(&mut self, export: ExportId) -> NodeId {
        let node = self.plain(NodeTemplate::Return);
        self.graph_mut()
            .nodes
            .iter_mut()
            .find(|n| n.id == node)
            .unwrap()
            .property = NodeProperty::Export(Some(export));
        self.refresh(node);
        node
    }
    fn compile(&self) -> Result<CompiledProgram, ProgramCompileError> {
        self.compile_with_catalog(std::slice::from_ref(&self.catalog))
    }
    fn compile_with_catalog(
        &self,
        catalog: &[crate::LibraryCatalogEntry],
    ) -> Result<CompiledProgram, ProgramCompileError> {
        compile_definition(CompileDefinitionInput {
            owner: self.owner,
            definition: &self.definition,
            library_catalog: catalog,
            source: blueprint::DefinitionSourceKey {
                definition: self.definition.id,
                resource: blueprint::FrozenResourceRef {
                    project: self.owner.project,
                    resource: self.owner.resource,
                    kind: blueprint::ResourceKind::Blueprint,
                    version: blueprint::ResourceVersion::Author {
                        project_revision: 1,
                        document_revision: 1,
                        fingerprint: [6; 32],
                    },
                },
            },
            required_bindings: &BTreeMap::new(),
            imports: &BTreeMap::new(),
            host_specs: &[],
            module: CompileModuleKind::Blueprint {
                main_graph: self.definition.main_event_graph.unwrap(),
            },
        })
    }
    fn capture() -> Self {
        Self::new(LibraryErrorMode::CaptureBusiness)
    }
    fn assert_branch_rejected(&self) {
        // These are valid author graphs; only executable branch availability rejects them.
        self.definition.validate(Default::default()).unwrap();
        let error = self.compile().unwrap_err();
        assert!(
            error.message.contains("capture")
                || error.message.contains("branch")
                || error.message.contains("dominat"),
            "unexpected non-branch error: {error}"
        );
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
fn capture_compile_keeps_exact_binding_and_host_ports_out_of_callable_outputs() {
    let mut f = Fixture::capture();
    let success = f.sink(PinType::Number);
    let failure = f.sink(PinType::String);
    let add = f.plain(NodeTemplate::Add);
    let constant = f.plain(NodeTemplate::Float);
    let append = f.plain(NodeTemplate::Append);
    f.connect(f.call, "completed", success, "exec");
    f.connect(f.call, "failed", failure, "exec");
    f.connect(f.call, &f.result_key(), add, "a");
    f.connect(constant, "value", add, "b");
    f.connect(add, "result", success, "value");
    let code = library_error_port_id("code").unwrap();
    f.connect(f.call, &code.to_string(), append, "a");
    f.connect(append, "out", failure, "value");
    let program = f.compile().unwrap();
    let node = &program.graphs[&f.graph].nodes[&runtime_id(f.call)];
    let NodeKind::LibraryTask { call } = &node.kind else {
        panic!()
    };
    assert_eq!(call.error_mode(), LibraryErrorMode::CaptureBusiness);
    assert_eq!(call.reference(), &f.catalog.reference);
    assert_eq!(call.output_types().len(), 1);
    for key in ["code", "message", "field"] {
        let port = library_error_port_id(key).unwrap();
        assert!(!call.output_types().contains_key(&port.to_string()));
        assert_eq!(node.output_types[&port.to_string()], ValueType::Str);
        assert_eq!(
            program.sources.pins[&(f.graph, runtime_id(f.call), port.to_string())].port,
            Some(port)
        );
    }
    assert_eq!(node.execution_outputs["completed"], runtime_id(success));
    assert_eq!(node.execution_outputs["failed"], runtime_id(failure));
    let expected_output_types = node.output_types.clone();
    blueprint::PreparedProgram::prepare(Arc::new(program)).unwrap();
    let encoded = serde_json::to_vec(&f.definition).unwrap();
    f.definition = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(
        f.compile().unwrap().graphs[&f.graph].nodes[&runtime_id(f.call)].output_types,
        expected_output_types
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
fn success_output_on_failed_flow_is_rejected() {
    let mut f = Fixture::capture();
    let sink = f.sink(PinType::Number);
    f.connect(f.call, "failed", sink, "exec");
    f.connect(f.call, &f.result_key(), sink, "value");
    f.assert_branch_rejected();
}
#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
fn error_output_on_success_flow_is_rejected_through_pure_data_dependencies() {
    let mut f = Fixture::capture();
    let sink = f.sink(PinType::String);
    let append = f.plain(NodeTemplate::Append);
    f.connect(f.call, "completed", sink, "exec");
    f.connect(
        f.call,
        &library_error_port_id("message").unwrap().to_string(),
        append,
        "a",
    );
    f.connect(append, "out", sink, "value");
    f.assert_branch_rejected();
}
#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
fn merged_success_and_failure_reachability_does_not_grant_output() {
    let mut f = Fixture::capture();
    let sink = f.sink(PinType::Number);
    f.connect(f.call, "completed", sink, "exec");
    f.connect(f.call, "failed", sink, "exec");
    f.connect(f.call, &f.result_key(), sink, "value");
    f.assert_branch_rejected();
}
#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
fn another_real_event_entry_cannot_bypass_capture_branch() {
    let mut f = Fixture::capture();
    let sink = f.sink(PinType::Number);
    let other = f.second_entry();
    f.connect(f.call, "completed", sink, "exec");
    f.connect(other, "then", sink, "exec");
    f.connect(f.call, &f.result_key(), sink, "value");
    f.assert_branch_rejected();
}
#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
fn loop_cannot_make_last_visit_success_available_to_failure_path() {
    let mut f = Fixture::capture();
    let branch = f.plain(NodeTemplate::Branch);
    let sink = f.sink(PinType::Number);
    f.connect(f.call, "completed", branch, "exec");
    f.connect(f.call, "failed", branch, "exec");
    f.connect(branch, "true", sink, "exec");
    f.connect(sink, "then", f.call, "exec");
    f.connect(f.call, &f.result_key(), sink, "value");
    f.assert_branch_rejected();
}
#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
fn safe_repeated_visits_keep_separate_branch_qualified_consumers() {
    let mut f = Fixture::capture();
    let success = f.sink(PinType::Number);
    let failure = f.sink(PinType::String);
    f.connect(f.call, "completed", success, "exec");
    f.connect(f.call, &f.result_key(), success, "value");
    f.connect(f.call, "failed", failure, "exec");
    f.connect(
        f.call,
        &library_error_port_id("field").unwrap().to_string(),
        failure,
        "value",
    );
    f.connect(success, "then", f.call, "exec");
    f.connect(failure, "then", f.call, "exec");
    f.compile().unwrap();
}
#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
fn ordinary_propagating_task_does_not_gain_a_new_branch_restriction() {
    let mut f = Fixture::new(LibraryErrorMode::Propagate);
    let sink = f.sink(PinType::Number);
    let other = f.second_entry();
    f.connect(f.call, "completed", sink, "exec");
    f.connect(other, "then", sink, "exec");
    f.connect(f.call, &f.result_key(), sink, "value");
    let p = f.compile().unwrap();
    let n = &p.graphs[&f.graph].nodes[&runtime_id(f.call)];
    let NodeKind::LibraryTask { call } = &n.kind else {
        panic!()
    };
    assert_eq!(call.error_mode(), LibraryErrorMode::Propagate);
    assert_eq!(n.output_types.len(), 1);
    assert!(!n.execution_outputs.contains_key("failed"));
    assert!(
        !String::from_utf8(serde_json::to_vec(&f.definition).unwrap())
            .unwrap()
            .contains("error_mode")
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
fn output_task_cannot_implicitly_return_from_an_unconnected_failed_branch() {
    let mut f = Fixture::capture();
    let (export, output) = f.output_task();
    let success_return = f.return_node(export);
    f.connect(f.call, "completed", success_return, "exec");
    f.connect(f.call, &f.result_key(), success_return, &output.to_string());
    f.definition.validate(Default::default()).unwrap();
    let error = f.compile().unwrap_err();
    assert!(
        error.message.contains("Return"),
        "unexpected error: {error}"
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
fn output_task_accepts_explicit_typed_returns_on_both_capture_branches() {
    let mut f = Fixture::capture();
    let (export, output) = f.output_task();
    let success_return = f.return_node(export);
    let failed_return = f.return_node(export);
    let fallback = f.plain(NodeTemplate::Float);
    f.connect(f.call, "completed", success_return, "exec");
    f.connect(f.call, &f.result_key(), success_return, &output.to_string());
    f.connect(f.call, "failed", failed_return, "exec");
    f.connect(fallback, "value", failed_return, &output.to_string());
    f.compile().unwrap();
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
fn c3_same_digest_external_tasks_compile_their_exact_package_source() {
    // Use the same statically sealed package fixture as the Project import
    // regressions. Both sources project one validated archive and contract.
    use cell_blueprint_function_wasm::{
        pack::pack_library,
        package::{PackageFile, write_zip},
    };
    let archive = write_zip(
        &pack_library(
            vec![PackageFile::new(
                "code/math.wasm",
                c3_package_fixture::module(Default::default()),
            )],
            PackageFile::new("license.txt", b"fixture license\n".to_vec()),
            vec![],
        )
        .unwrap(),
    )
    .unwrap();
    let package = crate::FunctionPackageDocument::from_archive(&archive).unwrap();
    let mut f = Fixture::new(LibraryErrorMode::Propagate);
    let mut catalog = Vec::new();
    for _ in 0..2 {
        let source = blueprint_definition::LibraryPackageSource {
            project: f.owner.project,
            asset: f.ids.generate::<db::AssetId>().into_raw(),
            revision: f.ids.generate::<db::AssetRevisionId>().into_raw(),
        };
        catalog.push(
            package
                .catalog_entries(source)
                .unwrap()
                .into_iter()
                .find(|entry| entry.reference.identity.function_id == "lerp")
                .unwrap(),
        );
    }
    assert_eq!(catalog[0].reference, catalog[1].reference);
    assert_ne!(catalog[0].package_source, catalog[1].package_source);
    // Remove the unrelated builtin node, retaining the adapter's actual entry.
    let old = f.call;
    let graph = f.graph_mut();
    graph.nodes.retain(|node| node.id != old);
    graph.connections.clear();
    // Use the same presentation cleanup as the formal editor snapshot path:
    // create_call validates the whole Definition, including node membership.
    graph
        .presentation
        .retain_graph(&graph.nodes, &graph.connections);
    f.definition.library_imports.clear();
    f.definition.validate(Default::default()).unwrap();
    let entry = f.definition.handlers[0].entry;
    let mut calls = Vec::new();
    for implementation in &catalog {
        let node = crate::function_library::create_call(
            &mut f.definition,
            f.graph,
            implementation.clone(),
            [200., 0.],
        )
        .unwrap();
        f.refresh(node);
        calls.push(node);
    }
    f.connect(entry, "then", calls[0], "exec");
    f.connect(calls[0], "completed", calls[1], "exec");
    // Deliberately provide source B first: A must not compile to the first
    // matching digest, and required call deduplication must retain both sources.
    catalog.reverse();
    let program = compile_definition(CompileDefinitionInput {
        owner: f.owner,
        definition: &f.definition,
        library_catalog: &catalog,
        source: blueprint::DefinitionSourceKey {
            definition: f.definition.id,
            resource: blueprint::FrozenResourceRef {
                project: f.owner.project,
                resource: f.owner.resource,
                kind: blueprint::ResourceKind::Blueprint,
                version: blueprint::ResourceVersion::Author {
                    project_revision: 1,
                    document_revision: 1,
                    fingerprint: [6; 32],
                },
            },
        },
        required_bindings: &BTreeMap::new(),
        imports: &BTreeMap::new(),
        host_specs: &[],
        module: CompileModuleKind::Blueprint {
            main_graph: f.graph,
        },
    })
    .unwrap();
    assert_eq!(program.required_library_calls.len(), 2);
    for (node, expected) in calls.iter().zip(catalog.iter().rev()) {
        let NodeKind::LibraryTask { call } =
            &program.graphs[&f.graph].nodes[&runtime_id(*node)].kind
        else {
            panic!("external scalar profile must remain a Task")
        };
        assert_eq!(call.reference(), &expected.reference);
        assert_eq!(call.package_source(), expected.package_source);
    }
    assert_ne!(
        program.required_library_calls[0],
        program.required_library_calls[1]
    );
    blueprint::PreparedProgram::prepare(Arc::new(program)).unwrap();
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
fn m6d_sync_capture_compile_preserves_function_abi_and_all_source_ports_after_reopen() {
    let mut f = Fixture::sync_capture();
    let success = f.sink(PinType::Number);
    let failure = f.sink(PinType::String);
    f.connect(f.call, "then", success, "exec");
    f.connect(f.call, "failed", failure, "exec");
    f.connect(f.call, &f.result_key(), success, "value");
    f.connect(
        f.call,
        &library_error_port_id("code").unwrap().to_string(),
        failure,
        "value",
    );
    let program = f.compile().unwrap();
    let node = &program.graphs[&f.graph].nodes[&runtime_id(f.call)];
    let NodeKind::LibraryFunction { call } = &node.kind else {
        panic!()
    };
    assert!(!call.is_task());
    assert!(!call.is_write());
    assert!(!node.kind.can_suspend());
    assert_eq!(call.output_types().len(), 1);
    assert_eq!(node.output_types.len(), 4);
    for key in ["code", "message", "field"] {
        let port = library_error_port_id(key).unwrap();
        assert_eq!(
            program.sources.pins[&(f.graph, runtime_id(f.call), port.to_string())].port,
            Some(port)
        );
    }
    let original = node.output_types.clone();
    blueprint::PreparedProgram::prepare(Arc::new(program)).unwrap();
    let bytes = serde_json::to_vec(&f.definition).unwrap();
    f.definition = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        f.compile().unwrap().graphs[&f.graph].nodes[&runtime_id(f.call)].output_types,
        original
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
fn m6d_sync_success_on_failed_branch_and_error_on_then_branch_are_rejected() {
    for success_on_failed in [false, true] {
        let mut f = Fixture::sync_capture();
        let sink = f.sink(if success_on_failed {
            PinType::Number
        } else {
            PinType::String
        });
        f.connect(
            f.call,
            if success_on_failed { "failed" } else { "then" },
            sink,
            "exec",
        );
        let output = if success_on_failed {
            f.result_key()
        } else {
            library_error_port_id("message").unwrap().to_string()
        };
        f.connect(f.call, &output, sink, "value");
        f.assert_branch_rejected();
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
fn m6d_pure_function_rejects_explicit_sync_capture_flow() {
    let mut f = Fixture::sync_capture();
    let (export, output) = f.output_task();
    let interface = f
        .definition
        .interfaces
        .iter_mut()
        .find(|entry| entry.id == export)
        .unwrap();
    interface.kind = InterfaceKind::Function;
    interface.purity = FunctionPurity::Pure;
    let entry = f
        .definition
        .graph(f.graph)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.template == NodeTemplate::BeginPlay)
        .unwrap()
        .id;
    let node = f
        .graph_mut()
        .nodes
        .iter_mut()
        .find(|node| node.id == entry)
        .unwrap();
    node.template = NodeTemplate::FunctionEntry;
    node.property = NodeProperty::Export(Some(export));
    f.graph_mut().connections.clear();
    f.refresh(entry);
    let returned = f.return_node(export);
    f.connect(entry, "then", returned, "exec");
    f.connect(f.call, &f.result_key(), returned, &output.to_string());
    f.definition.validate(Default::default()).unwrap();
    // Establish a valid Pure Function first. The only semantic difference in
    // the rejected candidate is this existing call's explicit capture mode.
    let call_id = f.call;
    let NodeProperty::LibraryCall(call) = &mut f
        .graph_mut()
        .nodes
        .iter_mut()
        .find(|node| node.id == call_id)
        .unwrap()
        .property
    else {
        unreachable!()
    };
    call.error_mode = LibraryErrorMode::Propagate;
    f.refresh(f.call);
    f.compile().unwrap();
    let NodeProperty::LibraryCall(call) = &mut f
        .graph_mut()
        .nodes
        .iter_mut()
        .find(|node| node.id == call_id)
        .unwrap()
        .property
    else {
        unreachable!()
    };
    call.error_mode = LibraryErrorMode::CaptureBusiness;
    f.refresh(f.call);
    f.definition.validate(Default::default()).unwrap();
    let error = f.compile().unwrap_err();
    assert!(
        error.message.contains("pure function") && error.message.contains("capture"),
        "{error}"
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
fn m6d_compiler_preserves_exact_asset_revision_for_identical_callable_contracts() {
    let mut f = Fixture::sync_capture();
    let original = f.catalog.clone();
    let mut other = original.clone();
    let source = other.package_source.as_mut().unwrap();
    source.asset = f.ids.generate::<db::AssetId>().into_raw();
    source.revision = f.ids.generate::<db::AssetRevisionId>().into_raw();
    let second =
        crate::function_library::create_call(&mut f.definition, f.graph, other.clone(), [500., 0.])
            .unwrap();
    // The wrong same-ref/spec source intentionally appears first in the catalog.
    let program = f
        .compile_with_catalog(&[other.clone(), original.clone()])
        .unwrap();
    let graph = &program.graphs[&f.graph];
    let NodeKind::LibraryFunction { call: first } = &graph.nodes[&runtime_id(f.call)].kind else {
        panic!()
    };
    let NodeKind::LibraryFunction { call: second } = &graph.nodes[&runtime_id(second)].kind else {
        panic!()
    };
    assert_eq!(first.reference(), second.reference());
    assert_eq!(first.spec(), second.spec());
    assert_eq!(first.package_source(), original.package_source);
    assert_eq!(second.package_source(), other.package_source);
    // Remove the independently selected error mode before testing only provenance.
    assert_ne!(
        (*first.as_ref())
            .clone()
            .with_error_mode(LibraryErrorMode::Propagate)
            .unwrap(),
        *second.as_ref()
    );
    assert!(
        program
            .required_library_calls
            .iter()
            .any(|call| call.package_source() == original.package_source)
    );
    assert!(
        program
            .required_library_calls
            .iter()
            .any(|call| call.package_source() == other.package_source)
    );
}
