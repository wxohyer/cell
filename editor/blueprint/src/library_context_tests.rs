//! Author/compile regressions using the real reducer, adapter, working state and Project session.
//! Catalog fixtures are declared compile inputs; these tests do not execute a trusted Host.
use super::*;
use crate::function_library::*;
use blueprint_definition::{LibraryCallProperty, LibraryContextTarget};
use cell_id::{IdGenerator, IdGeneratorExt, NamespacedIdGenerator, SequenceIdGenerator};
use cell_project::{ProjectDomainAdapter, ProjectDomainWorkingState};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticValue};
use std::{collections::BTreeMap, sync::Arc};

struct Fixture {
    asset: db::AssetId,
    document: library_document::LibraryDocument,
    entry: LibraryCatalogEntry,
    node: NodeId,
    first: BindingId,
    second: BindingId,
    instance: BindingId,
    resource: BindingId,
    input: PortId,
    parameter: FieldId,
}
fn name(value: &str) -> SemanticName {
    value.parse().unwrap()
}
fn fixture() -> Fixture {
    let mut ids = SequenceIdGenerator::new(131_000_000);
    let asset: db::AssetId = ids.generate();
    let mut definition = behavior::deterministic_initial_behavior::<
        cell_project::ProjectDomainAssetReference,
        BindingId,
    >(asset.into_raw())
    .definition;
    let graph = definition.graphs[0].id;
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    let mut callable = library.functions.remove(0);
    callable.id = "write_test_number".into();
    callable.name = "Scoped editor test".into();
    callable.effect = CallableEffect::Write;
    callable.call_kind = CallableKind::Function;
    callable.determinism = CallableDeterminism::Unspecified;
    callable.query_epoch = QueryEpoch::None;
    callable.host_context = Some(HostContextSpec::BoundObject {
        object_kind: HostContextObjectKind::UiWidget,
    });
    callable.capabilities = vec!["ui.set_value".into()];
    callable.inputs = vec![CallablePortSpec {
        key: "value".into(),
        name: "Value".into(),
        value_type: ScalarType::Number,
        default: Some(AuthorValue::Number(0.)),
        constraints: ScalarConstraints::None,
    }];
    callable.parameters = vec![CallableParameterSpec {
        key: "offset".into(),
        name: "Offset".into(),
        value_type: ScalarType::Number,
        default: Some(AuthorValue::Number(0.5)),
        constraints: ScalarConstraints::None,
    }];
    callable.outputs.clear();
    callable.errors.clear();
    library.functions = vec![callable];
    let entry = LibraryCatalogEntry {
        reference: ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id: "write_test_number".into(),
                contract_version: "1.0.0".into(),
                contract_digest: cell_blueprint_function::contract_digest(
                    &library,
                    "write_test_number",
                )
                .unwrap(),
            },
            implementation: ImplementationRef::Builtin {
                implementation_release: "editor-context-test-1".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            },
        },
        package_source: None,
        library: Arc::new(library),
    };
    let first = ids.generate();
    let second = ids.generate();
    let instance = ids.generate();
    let resource = ids.generate();
    for (id, label, kind) in [
        (first, "Same name", BindingKind::LocalTarget),
        (second, "Same name", BindingKind::LocalTarget),
        (instance, "UI instance", BindingKind::LocalTarget),
        (resource, "Resource", BindingKind::Resource),
    ] {
        definition.bindings.push(BindingDeclaration {
            id,
            name: label.into(),
            kind,
        });
    }
    let node = create_call(&mut definition, graph, entry.clone(), [40., 30.]).unwrap();
    let input = derive_port_id(
        entry.library.namespace,
        "write_test_number",
        CallablePortRole::Input,
        "value",
    )
    .unwrap();
    let parameter =
        derive_parameter_id(entry.library.namespace, "write_test_number", "offset").unwrap();
    let call = definition.graphs[0]
        .data
        .nodes
        .iter_mut()
        .find(|n| n.id == node)
        .unwrap();
    let NodeProperty::LibraryCall(property) = &mut call.property else {
        unreachable!()
    };
    property
        .input_overrides
        .insert(input, AuthorValue::Number(7.));
    property
        .parameter_overrides
        .insert(parameter, AuthorValue::Number(0.25));
    let flow = call
        .dynamic_pins
        .iter()
        .position(|p| p.direction == PinDirection::Input && p.data_type == PinType::Flow)
        .unwrap();
    let data = call
        .dynamic_pins
        .iter()
        .position(|p| p.direction == PinDirection::Input && p.data_type == PinType::Number)
        .unwrap();
    let flow_pin = call.pins[flow];
    let data_pin = call.pins[data];
    let begin = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
    let constant = NodeData::new(ids.generate(), NodeTemplate::Float);
    definition.graphs[0].data.connections.extend([
        ConnectionData {
            from_node: begin.id,
            from_pin: begin.pins[0],
            to_node: node,
            to_pin: flow_pin,
        },
        ConnectionData {
            from_node: constant.id,
            from_pin: constant.pins[0],
            to_node: node,
            to_pin: data_pin,
        },
    ]);
    definition.graphs[0].data.push_node(begin, [0., 0.]);
    definition.graphs[0].data.push_node(constant, [10., 60.]);
    let document = BlueprintLibraryDocument::new(
        definition,
        LibraryRequirements {
            host_kind: LibraryHostKind::Ui,
            bindings: BTreeMap::from([
                (
                    first,
                    BindingRequirement::Local {
                        object_kind: ObjectKind::UiWidget,
                    },
                ),
                (
                    second,
                    BindingRequirement::Local {
                        object_kind: ObjectKind::UiWidget,
                    },
                ),
                (
                    instance,
                    BindingRequirement::Local {
                        object_kind: ObjectKind::UiInstance,
                    },
                ),
                (
                    resource,
                    BindingRequirement::Resource {
                        resource_kind: ResourceKind::Ui,
                        default: None,
                    },
                ),
            ]),
        },
    );
    document.validate(Default::default()).unwrap();
    Fixture {
        asset,
        document,
        entry,
        node,
        first,
        second,
        instance,
        resource,
        input,
        parameter,
    }
}
fn node(f: &Fixture) -> &NodeData {
    f.document.definition.graphs[0]
        .data
        .nodes
        .iter()
        .find(|n| n.id == f.node)
        .unwrap()
}
fn call(f: &Fixture) -> &LibraryCallProperty {
    let NodeProperty::LibraryCall(property) = &node(f).property else {
        unreachable!()
    };
    property
}
fn set_target(
    document: &mut library_document::LibraryDocument,
    id: NodeId,
    target: Option<BindingId>,
) {
    let NodeProperty::LibraryCall(property) = &mut document.definition.graphs[0]
        .data
        .nodes
        .iter_mut()
        .find(|n| n.id == id)
        .unwrap()
        .property
    else {
        unreachable!()
    };
    property.context_target = target.map(|binding| LibraryContextTarget::Binding { binding });
}
fn request(f: &Fixture, revision: u64, value: SemanticValue) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: node_semantic_ref(
            f.asset.into_raw(),
            GraphTarget::Definition {
                definition: f.document.definition.id,
                graph: f.document.definition.graphs[0].id,
            },
            f.node,
        ),
        operation: name("blueprint.property_set"),
        arguments: BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.library_context".into()),
            ),
            (name("blueprint.property_value"), value),
        ]),
        expected_revision: Some(revision),
        dry_run: false,
    }
}
fn working(f: &Fixture) -> (Vec<u8>, Arc<dyn ProjectDomainWorkingState>) {
    let bytes = library_document::encode_library(&f.document).unwrap();
    let state = crate::program_adapter::incremental::open_library(f.asset, &bytes, vec![])
        .unwrap()
        .unwrap();
    (bytes, state)
}

#[test]
fn context_confirm_full_and_incremental_match_and_keep_overrides_pins_wires_and_inverse_bytes() {
    let f = fixture();
    let (bytes, state) = working(&f);
    let action = request(&f, 0, context_value(f.first));
    let prepared = state.prepare_action(f.asset, 0, &action).unwrap().unwrap();
    assert_eq!(
        state.encode(),
        bytes,
        "preparing/dropping a candidate is not confirmed author mutation"
    );
    assert!(serde_json::to_vec(&prepared.delta).unwrap().len() < 4096);
    assert!(!prepared.diff.changes.is_empty());
    let diff = serde_json::to_string(&prepared.diff).unwrap();
    assert!(
        diff.contains(&f.first.to_string()),
        "semantic diff must retain the actual persistent target identity"
    );
    assert!(
        !diff.contains("behavior.graph_record"),
        "the narrow context edit must not replace a graph record"
    );
    let full = BlueprintLibraryProjectAdapter::new()
        .apply_action_with_sources(f.asset, &bytes, 0, &action, &Default::default())
        .unwrap();
    let applied = state.transition(&prepared.delta, false).unwrap();
    assert_eq!(
        applied.encode(),
        full.bytes,
        "typed and full formal reducers must publish identical author bytes"
    );
    let mut expected = f.document.clone();
    set_target(&mut expected, f.node, Some(f.first));
    assert_eq!(
        library_document::decode_library(&applied.encode()).unwrap(),
        expected
    );
    assert_eq!(
        expected.definition.graphs[0].data.connections,
        f.document.definition.graphs[0].data.connections
    );
    let after_node = expected.definition.graphs[0]
        .data
        .nodes
        .iter()
        .find(|n| n.id == f.node)
        .unwrap();
    assert_eq!(after_node.pins, node(&f).pins);
    assert_eq!(after_node.dynamic_pins, node(&f).dynamic_pins);
    let NodeProperty::LibraryCall(after_call) = &after_node.property else {
        unreachable!()
    };
    assert_eq!(after_call.input_overrides, call(&f).input_overrides);
    assert_eq!(after_call.parameter_overrides, call(&f).parameter_overrides);
    let undone = applied.transition(&prepared.delta, true).unwrap();
    assert_eq!(undone.encode(), bytes);
    let redone = undone.transition(&prepared.delta, false).unwrap();
    assert_eq!(redone.encode(), full.bytes);
    assert!(
        applied.transition(&prepared.delta, false).is_err(),
        "do not replay an accepted non-noop delta"
    );
    let no_change_request = request(&f, 1, context_value(f.first));
    let mut no_change = applied
        .prepare_action(f.asset, 1, &no_change_request)
        .unwrap()
        .unwrap();
    assert!(no_change.diff.changes.is_empty());
    assert!(no_change.reverse_diff.changes.is_empty());
    assert!(
        applied
            .is_noop_action(f.asset, 1, &no_change_request, &no_change)
            .unwrap()
    );
    assert!(
        applied.transition(&no_change.delta, false).is_err(),
        "ephemeral no-op proof must never enter the history/recovery delta path"
    );
    assert!(applied.transition(&no_change.delta, true).is_err());
    assert!(
        applied
            .is_noop_action(f.asset, 2, &no_change_request, &no_change)
            .is_err()
    );
    assert!(
        !state
            .is_noop_action(f.asset, 1, &no_change_request, &no_change)
            .unwrap(),
        "proof must be recomputed against the actual current author body"
    );
    let another_request = request(&f, 1, context_value(f.first));
    assert!(
        !applied
            .is_noop_action(f.asset, 1, &another_request, &no_change)
            .unwrap(),
        "same intent with a different request identity cannot reuse the proof"
    );
    let mut other_field = no_change_request.clone();
    other_field.arguments.insert(
        name("blueprint.property_name"),
        SemanticValue::Text("library.other".into()),
    );
    assert!(
        !applied
            .is_noop_action(f.asset, 1, &other_field, &no_change)
            .unwrap()
    );
    no_change.delta["library_context_noop"]["context_target"] =
        serde_json::to_value(LibraryContextTarget::Binding { binding: f.second }).unwrap();
    assert!(
        !applied
            .is_noop_action(f.asset, 1, &no_change_request, &no_change)
            .unwrap(),
        "forged target proof cannot claim current authorship equality"
    );
    assert_eq!(applied.encode(), full.bytes);
}

#[test]
fn context_bad_payload_and_binding_kinds_fail_in_both_paths_without_losing_author_data() {
    let f = fixture();
    let (bytes, state) = working(&f);
    let foreign: BindingId = cell_id::SystemIdGenerator.generate();
    let invalid = [
        context_value(foreign),
        context_value(f.resource),
        context_value(f.instance),
        SemanticValue::Text(f.first.to_string()),
        SemanticValue::Object(BTreeMap::from([
            (
                name("library.binding"),
                SemanticValue::Text(f.first.to_string()),
            ),
            (name("library.extra"), SemanticValue::Bool(true)),
        ])),
        SemanticValue::Object(BTreeMap::from([(
            name("library.binding"),
            SemanticValue::Number(1.),
        )])),
    ];
    for value in invalid {
        let action = request(&f, 0, value);
        assert!(
            state.prepare_action(f.asset, 0, &action).is_err(),
            "incremental accepted {:?}",
            action.arguments
        );
        assert!(
            BlueprintLibraryProjectAdapter::new()
                .apply_action_with_sources(f.asset, &bytes, 0, &action, &Default::default())
                .is_err()
        );
        assert_eq!(state.encode(), bytes);
    }
    let mut wrong_owner = request(&f, 0, context_value(f.first));
    wrong_owner.target = node_semantic_ref(
        cell_id::SystemIdGenerator.next_raw(),
        GraphTarget::Definition {
            definition: f.document.definition.id,
            graph: f.document.definition.graphs[0].id,
        },
        f.node,
    );
    assert!(state.prepare_action(f.asset, 0, &wrong_owner).is_err());
    assert_eq!(state.encode(), bytes);
}

#[test]
fn forged_context_delta_cannot_modify_input_or_parameter_or_retarget_a_non_widget() {
    let f = fixture();
    let (bytes, state) = working(&f);
    let prepared = state
        .prepare_action(f.asset, 0, &request(&f, 0, context_value(f.first)))
        .unwrap()
        .unwrap();
    let mut changed = call(&f).clone();
    changed.context_target = Some(LibraryContextTarget::Binding { binding: f.first });
    changed
        .input_overrides
        .insert(f.input, AuthorValue::Number(123.));
    let mut forged = prepared.delta.clone();
    forged["edit"]["after"] = serde_json::to_value(NodeProperty::LibraryCall(changed)).unwrap();
    assert!(
        state.transition(&forged, false).is_err(),
        "context target and input overrides cannot share one forged field delta"
    );
    let mut changed = call(&f).clone();
    changed.context_target = Some(LibraryContextTarget::Binding { binding: f.first });
    changed
        .parameter_overrides
        .insert(f.parameter, AuthorValue::Number(99.));
    let mut forged = prepared.delta.clone();
    forged["edit"]["after"] = serde_json::to_value(NodeProperty::LibraryCall(changed)).unwrap();
    assert!(
        state.transition(&forged, false).is_err(),
        "context target and parameter overrides cannot share one forged field delta"
    );
    let mut changed = call(&f).clone();
    changed.context_target = Some(LibraryContextTarget::Binding {
        binding: f.instance,
    });
    let mut forged = prepared.delta.clone();
    forged["edit"]["after"] = serde_json::to_value(NodeProperty::LibraryCall(changed)).unwrap();
    assert!(
        state.transition(&forged, false).is_err(),
        "replay must retain the owning LibraryRequirements category check"
    );
    assert_eq!(state.encode(), bytes);
}

fn compile(
    f: &Fixture,
    document: &library_document::LibraryDocument,
    catalog: &[LibraryCatalogEntry],
    bindings: &BTreeMap<BindingId, blueprint::CompiledBindingRequirement>,
) -> Result<blueprint::CompiledProgram, ProgramCompileError> {
    compile_module(f, document, catalog, bindings, CompileModuleKind::Ui)
}
fn compile_module(
    f: &Fixture,
    document: &library_document::LibraryDocument,
    catalog: &[LibraryCatalogEntry],
    bindings: &BTreeMap<BindingId, blueprint::CompiledBindingRequirement>,
    module: CompileModuleKind,
) -> Result<blueprint::CompiledProgram, ProgramCompileError> {
    let owner = blueprint::SourceOwner {
        project: cell_id::SystemIdGenerator.next_raw(),
        resource: f.asset.into_raw(),
        definition: document.definition.id,
    };
    compile_definition(CompileDefinitionInput {
        owner,
        definition: &document.definition,
        library_catalog: catalog,
        source: blueprint::DefinitionSourceKey {
            definition: document.definition.id,
            resource: blueprint::FrozenResourceRef {
                project: owner.project,
                resource: owner.resource,
                kind: blueprint::ResourceKind::BlueprintLibrary,
                version: blueprint::ResourceVersion::Author {
                    project_revision: 1,
                    document_revision: 0,
                    fingerprint: [9; 32],
                },
            },
        },
        required_bindings: bindings,
        imports: &BTreeMap::new(),
        host_specs: &[],
        module,
    })
}
#[test]
fn compile_bound_call_uses_declared_target_and_rejects_missing_kind_catalog_or_external_context() {
    let f = fixture();
    let bindings = BTreeMap::from([
        (
            f.first,
            blueprint::CompiledBindingRequirement::Local {
                object_kind: ObjectKind::UiWidget,
            },
        ),
        (
            f.second,
            blueprint::CompiledBindingRequirement::Local {
                object_kind: ObjectKind::UiWidget,
            },
        ),
        (
            f.instance,
            blueprint::CompiledBindingRequirement::Local {
                object_kind: ObjectKind::UiInstance,
            },
        ),
        (
            f.resource,
            blueprint::CompiledBindingRequirement::Resource {
                resource_kind: ResourceKind::Ui,
            },
        ),
    ]);
    let unconfigured = compile(&f, &f.document, &[f.entry.clone()], &bindings).unwrap_err();
    assert_eq!(unconfigured.graph, Some(f.document.definition.graphs[0].id));
    assert_eq!(unconfigured.node, Some(f.node));
    assert_eq!(
        unconfigured.message,
        "尚未配置函数 Host 上下文（对象绑定或公开属性）"
    );
    let mut document = f.document.clone();
    set_target(&mut document, f.node, Some(f.second));
    let program = compile(&f, &document, &[f.entry.clone()], &bindings).unwrap();
    assert_eq!(program.required_library_calls.len(), 1);
    assert_eq!(
        program.required_library_calls[0].context_target(),
        Some(f.second),
        "same-name bindings are distinct declared identities"
    );
    blueprint::PreparedProgram::prepare(Arc::new(program)).unwrap();
    let mut wrong = bindings.clone();
    wrong.insert(
        f.second,
        blueprint::CompiledBindingRequirement::Local {
            object_kind: ObjectKind::Entity,
        },
    );
    let failure = compile(&f, &document, &[f.entry.clone()], &wrong).unwrap_err();
    assert!(failure.message.contains("UiWidget"), "{failure:?}");
    assert!(
        compile(&f, &document, &[], &bindings)
            .unwrap_err()
            .message
            .contains("精确实现不可用")
    );
    let mut external = f.entry.clone();
    external.reference.implementation = ImplementationRef::Wasm {
        package_digest: format!("sha256:{}", "2".repeat(64)),
        module_digest: format!("sha256:{}", "3".repeat(64)),
        entry_key: 1,
        abi_version: 1,
        profile: SCALAR_WASM_PROFILE.into(),
    };
    let source = LibraryPackageSource {
        project: cell_id::SystemIdGenerator.next_raw(),
        asset: cell_id::SystemIdGenerator.next_raw(),
        revision: cell_id::SystemIdGenerator.next_raw(),
    };
    external.package_source = Some(source);
    let mut external_document = document.clone();
    external_document.definition.library_imports[0].callables[0] = external.reference.clone();
    external_document.definition.library_imports[0].package_source = Some(source);
    assert!(
        library_document::encode_library(&external_document).is_err(),
        "all external identities match, but Host context still cannot cross the profile gate"
    );
    assert!(compile(&f, &external_document, &[external], &bindings).is_err());
}

#[test]
fn ordinary_compute_none_keeps_property_bytes_and_save_reopen_encoding() {
    let mut f = fixture();
    let definition = &mut f.document.definition;
    definition.bindings.clear();
    f.document.requirements.host_kind = LibraryHostKind::Utility;
    f.document.requirements.bindings.clear();
    let import = &mut definition.library_imports[0];
    let spec = &mut import.library.functions[0];
    spec.host_context = None;
    spec.effect = CallableEffect::Compute;
    spec.determinism = CallableDeterminism::InputDeterministic;
    spec.capabilities.clear();
    import.callables[0].identity.contract_digest =
        cell_blueprint_function::contract_digest(&import.library, "write_test_number").unwrap();
    let node = definition.graphs[0]
        .data
        .nodes
        .iter_mut()
        .find(|n| n.id == f.node)
        .unwrap();
    let NodeProperty::LibraryCall(property) = &mut node.property else {
        unreachable!()
    };
    property.input_overrides.clear();
    property.parameter_overrides.clear();
    let expected = format!(
        r#"{{"import":"{}","function_id":"write_test_number","input_overrides":{{}},"parameter_overrides":{{}}}}"#,
        property.import.unwrap()
    );
    assert_eq!(serde_json::to_string(property).unwrap(), expected);
    // Recompute the authored dynamic signature after this deliberate fixture
    // contract switch; no acceptance test silently migrates a real document.
    definition.graphs[0].data.connections.clear();
    let mut node = definition.graphs[0]
        .data
        .nodes
        .iter()
        .find(|n| n.id == f.node)
        .unwrap()
        .clone();
    node.dynamic_pins = node_signature(definition, definition.graphs[0].id, &node, &[]).unwrap();
    node.pins = node
        .dynamic_pins
        .iter()
        .map(|pin| NamespacedIdGenerator::new(*node.id.as_raw()).derive(format!("pin/{}", pin.id)))
        .collect();
    *definition.graphs[0]
        .data
        .nodes
        .iter_mut()
        .find(|n| n.id == f.node)
        .unwrap() = node;
    let bytes = library_document::encode_library(&f.document).unwrap();
    assert_eq!(
        library_document::encode_library(&library_document::decode_library(&bytes).unwrap())
            .unwrap(),
        bytes
    );
    assert!(!String::from_utf8(bytes).unwrap().contains("context_target"));
}

#[test]
fn fragments_keep_unconfigured_calls_but_never_carry_bound_object_identity() {
    use crate::fragment::{
        copy_blueprint_fragment_for_definition, paste_blueprint_fragment_for_definition,
    };
    let f = fixture();
    let graph = f.document.definition.graphs[0].id;
    let source_bytes = library_document::encode_library(&f.document).unwrap();
    let mut bound = f.document.clone();
    set_target(&mut bound, f.node, Some(f.first));
    let bound_bytes = library_document::encode_library(&bound).unwrap();
    assert!(copy_blueprint_fragment_for_definition(&bound.definition, graph, &[f.node]).is_err());
    assert_eq!(
        library_document::encode_library(&bound).unwrap(),
        bound_bytes
    );

    // The library contract and pins survive, but no object authority travels in
    // the clipboard: an explicitly unconfigured call remains a useful placeholder.
    let payload =
        copy_blueprint_fragment_for_definition(&f.document.definition, graph, &[f.node]).unwrap();
    assert_eq!(
        library_document::encode_library(&f.document).unwrap(),
        source_bytes
    );
    let foreign_graph = cell_id::SystemIdGenerator.generate();
    let mut foreign_definition = BlueprintDefinition::new(cell_id::SystemIdGenerator.generate());
    foreign_definition.graphs.push(GraphDefinition {
        id: foreign_graph,
        name: "Foreign destination".into(),
        locals: vec![],
        data: Default::default(),
    });
    let foreign = BlueprintLibraryDocument::new(
        foreign_definition,
        LibraryRequirements {
            host_kind: LibraryHostKind::Ui,
            bindings: BTreeMap::new(),
        },
    );
    let mut accepted = foreign.clone();
    let inserted = paste_blueprint_fragment_for_definition(
        &mut accepted.definition,
        foreign_graph,
        &payload,
        40.,
        50.,
    )
    .unwrap();
    assert_eq!(inserted.len(), 1);
    let pasted = &accepted.definition.graphs[0].data.nodes[0];
    assert_eq!(pasted.id, inserted[0]);
    assert_ne!(pasted.id, f.node);
    let NodeProperty::LibraryCall(pasted_call) = &pasted.property else {
        unreachable!()
    };
    assert_eq!(pasted_call.context_target, None);
    assert_eq!(pasted_call.input_overrides, call(&f).input_overrides);
    assert_eq!(
        pasted_call.parameter_overrides,
        call(&f).parameter_overrides
    );
    assert_eq!(pasted.dynamic_pins, node(&f).dynamic_pins);
    library_document::encode_library(&accepted).unwrap();

    // Inject only the otherwise-valid source BindingId into a valid clipboard.
    // Even the original Definition, where that exact ID exists, must not make
    // an externally supplied symbol-bound fragment acceptable.
    let mut malicious: serde_json::Value = serde_json::from_str(&payload).unwrap();
    let NodeProperty::LibraryCall(bound_call) = &bound.definition.graphs[0]
        .data
        .nodes
        .iter()
        .find(|node| node.id == f.node)
        .unwrap()
        .property
    else {
        unreachable!()
    };
    malicious["nodes"][0]["property"] =
        serde_json::to_value(NodeProperty::LibraryCall(bound_call.clone())).unwrap();
    let malicious = malicious.to_string();
    for (mut destination, target) in [(f.document.clone(), graph), (foreign, foreign_graph)] {
        let before = library_document::encode_library(&destination).unwrap();
        assert!(
            paste_blueprint_fragment_for_definition(
                &mut destination.definition,
                target,
                &malicious,
                0.,
                0.,
            )
            .is_err()
        );
        assert_eq!(
            library_document::encode_library(&destination).unwrap(),
            before,
            "rejected clipboard must not partially insert nodes, imports or bindings"
        );
    }
    assert_eq!(
        library_document::encode_library(&f.document).unwrap(),
        source_bytes
    );
}

#[cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]
mod session {
    use super::*;
    use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
    use cell_project::*;
    fn command(
        session: &ProjectResourceSession<cell_storage::MemoryStorage, SequenceIdGenerator>,
        principal: &PrincipalContext,
        value: ProjectCommand,
    ) -> ProjectSessionEditRequest {
        ProjectSessionEditRequest {
            expected: session.edit_cursor(),
            command: ProjectCommandRequest {
                command_id: cell_id::SystemIdGenerator.generate(),
                expected_revision: session.revision(),
                principal: principal.clone(),
                label: "Bind scoped UI context".into(),
                merge_key: None,
                dry_run: false,
                command: value,
            },
        }
    }
    #[test]
    fn real_project_prepare_no_apply_confirm_once_noop_history_and_saved_reopen() {
        pollster::block_on(async {
            let f = fixture();
            let bytes = library_document::encode_library(&f.document).unwrap();
            let mut ids = SequenceIdGenerator::new(132_000_000);
            let principal = PrincipalContext::new(ids.generate());
            let mut catalog = db::ResourceCatalog::new(ids.generate(), "Context Project");
            for capability in ["asset.view", "project.domain.edit", "project.domain.commit"] {
                catalog
                    .policies
                    .insert(PolicyRule::new(
                        ids.generate(),
                        SubjectSelector::Principal(principal.principal()),
                        capability.parse().unwrap(),
                        db::project_scope(&catalog).unwrap(),
                        Effect::Allow,
                    ))
                    .unwrap();
            }
            let now = chrono::Utc::now();
            catalog.assets.insert(
                f.asset,
                db::AssetRecord {
                    id: f.asset,
                    kind: library_document::library_asset_kind(),
                    path: db::AssetPath::new("Blueprints/context.bplibrary").unwrap(),
                    display_name: "Context".into(),
                    tags: Default::default(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                },
            );
            let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
            state.working_copies.insert(
                f.asset,
                ProjectWorkingCopy {
                    domain: "cell.blueprint_library".into(),
                    revision: 0,
                    dirty: false,
                    bytes: bytes.clone().into(),
                },
            );
            let mut session = ProjectResourceSession::create(
                cell_storage::MemoryStorage::default(),
                state,
                ProjectAccessMode::Writable,
                ids,
                db::HistoryLimits::default(),
            )
            .await
            .unwrap();
            session
                .register_domain_adapter(Arc::new(BlueprintLibraryProjectAdapter::new()))
                .unwrap();
            let cursor = session.edit_cursor();
            let history = session.history_state();
            let prepare_request = command(
                &session,
                &principal,
                ProjectCommand::ApplySemanticAction {
                    asset: f.asset,
                    request: request(&f, 0, context_value(f.first)),
                },
            );
            let draft = session
                .prepare_session_edit(&prepare_request)
                .await
                .unwrap();
            assert!(!draft.preview().changes.is_empty());
            drop(draft);
            assert_eq!(session.edit_cursor(), cursor);
            assert_eq!(session.history_state(), history);
            assert_eq!(
                session
                    .read_domain_document(&principal, f.asset)
                    .await
                    .unwrap()
                    .bytes
                    .as_ref(),
                bytes.as_slice()
            );
            let prepared = session
                .prepare_session_edit(&prepare_request)
                .await
                .unwrap();
            let accepted = session.apply_prepared_session_edit(prepared).await;
            assert_eq!(
                accepted.status,
                ProjectSessionEditStatus::AcceptedInSession,
                "{:?}",
                accepted.diagnostics
            );
            assert_eq!(session.edit_cursor().seq, cursor.seq + 1);
            assert_eq!(session.history_state().undo_len, history.undo_len + 1);
            let confirmed = session
                .read_domain_document(&principal, f.asset)
                .await
                .unwrap();
            let accepted_bytes = confirmed.bytes.as_ref().to_vec();
            let unchanged_cursor = session.edit_cursor();
            let unchanged_history = session.history_state();
            let no_op = command(
                &session,
                &principal,
                ProjectCommand::ApplySemanticAction {
                    asset: f.asset,
                    request: request(&f, confirmed.revision, context_value(f.first)),
                },
            );
            let plan = session.prepare_session_edit(&no_op).await.unwrap();
            let no_op_result = session.apply_prepared_session_edit(plan).await;
            assert_eq!(
                no_op_result.status,
                ProjectSessionEditStatus::AcceptedInSession
            );
            assert_eq!(session.edit_cursor(), unchanged_cursor);
            assert_eq!(session.history_state(), unchanged_history);
            let undo = command(&session, &principal, ProjectCommand::Undo);
            assert_eq!(
                session.accept_in_session(&undo).await.status,
                ProjectSessionEditStatus::AcceptedInSession
            );
            assert_eq!(
                session
                    .read_domain_document(&principal, f.asset)
                    .await
                    .unwrap()
                    .bytes
                    .as_ref(),
                bytes.as_slice()
            );
            let redo = command(&session, &principal, ProjectCommand::Redo);
            assert_eq!(
                session.accept_in_session(&redo).await.status,
                ProjectSessionEditStatus::AcceptedInSession
            );
            assert_eq!(
                session
                    .read_domain_document(&principal, f.asset)
                    .await
                    .unwrap()
                    .bytes
                    .as_ref(),
                accepted_bytes.as_slice()
            );
            let save = command(&session, &principal, ProjectCommand::SaveAll);
            let saved = session
                .save_all_in_session(&save.command, save.expected)
                .await;
            assert_eq!(
                saved.command.status,
                ProjectCommandStatus::Applied,
                "{:?}",
                saved.command.diagnostics
            );
            let mut reopened = ProjectResourceSession::open(
                session.into_storage(),
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(133_000_000),
                db::HistoryLimits::default(),
            )
            .await
            .unwrap();
            reopened
                .register_domain_adapter(Arc::new(BlueprintLibraryProjectAdapter::new()))
                .unwrap();
            let loaded = reopened
                .read_domain_document(&principal, f.asset)
                .await
                .unwrap();
            assert!(!loaded.dirty);
            assert_eq!(loaded.bytes.as_ref(), accepted_bytes.as_slice());
            let decoded = library_document::decode_library(&loaded.bytes).unwrap();
            let NodeProperty::LibraryCall(call) = &decoded.definition.graphs[0]
                .data
                .nodes
                .iter()
                .find(|n| n.id == f.node)
                .unwrap()
                .property
            else {
                unreachable!()
            };
            assert_eq!(
                call.context_target,
                Some(LibraryContextTarget::Binding { binding: f.first })
            );
        });
    }
}

fn animator_fixture() -> Fixture {
    let mut f = fixture();
    let mut library = (*f.entry.library).clone();
    library.functions[0].host_context = Some(HostContextSpec::BoundObject {
        object_kind: HostContextObjectKind::Animator,
    });
    library.functions[0].capabilities = vec!["animator.seek".into()];
    f.entry.reference.identity.contract_digest =
        cell_blueprint_function::contract_digest(&library, "write_test_number").unwrap();
    f.entry.library = Arc::new(library.clone());
    let import = &mut f.document.definition.library_imports[0];
    import.library = library;
    import.callables = vec![f.entry.reference.clone()];
    f.document.requirements.host_kind = LibraryHostKind::Scene;
    for id in [f.first, f.second] {
        f.document.requirements.bindings.insert(
            id,
            BindingRequirement::Local {
                object_kind: ObjectKind::Animator,
            },
        );
    }
    f.document.requirements.bindings.insert(
        f.instance,
        BindingRequirement::Local {
            object_kind: ObjectKind::Entity,
        },
    );
    f.document.validate(Default::default()).unwrap();
    f
}
#[test]
fn animator_library_context_is_typed_scene_only_in_compile_and_inspector() {
    let f = animator_fixture();
    let mut document = f.document.clone();
    set_target(&mut document, f.node, Some(f.first));
    let bindings = document
        .requirements
        .bindings
        .iter()
        .map(|(id, kind)| {
            (
                *id,
                match kind {
                    BindingRequirement::Local { object_kind } => {
                        blueprint::CompiledBindingRequirement::Local {
                            object_kind: *object_kind,
                        }
                    }
                    BindingRequirement::Resource { resource_kind, .. } => {
                        blueprint::CompiledBindingRequirement::Resource {
                            resource_kind: *resource_kind,
                        }
                    }
                },
            )
        })
        .collect::<BTreeMap<_, _>>();
    assert!(
        compile_module(
            &f,
            &document,
            &[f.entry.clone()],
            &bindings,
            CompileModuleKind::Scene
        )
        .is_ok()
    );
    for module in [
        CompileModuleKind::Ui,
        CompileModuleKind::Prefab,
        CompileModuleKind::Utility,
    ] {
        assert!(compile_module(&f, &document, &[f.entry.clone()], &bindings, module).is_err());
    }
    let mut wrong = bindings.clone();
    wrong.insert(
        f.first,
        blueprint::CompiledBindingRequirement::Local {
            object_kind: ObjectKind::Entity,
        },
    );
    assert!(
        compile_module(
            &f,
            &document,
            &[f.entry.clone()],
            &wrong,
            CompileModuleKind::Scene
        )
        .is_err()
    );
    let mut context = inspector_schema::InspectorContext {
        document: f.asset.into_raw(),
        graph: GraphTarget::Definition {
            definition: document.definition.id,
            graph: document.definition.graphs[0].id,
        },
        definition: Arc::new(document.definition.clone()),
        host_specs: vec![],
        library_bindings: Some(inspector_schema::LibraryBindingContext {
            public_ui_imports: Default::default(),
            host_kind: LibraryHostKind::Scene,
            bindings: BTreeMap::from([
                (f.first, ObjectKind::Animator),
                (f.second, ObjectKind::Animator),
                (f.instance, ObjectKind::Entity),
            ]),
        }),
    };
    let stale_editor =
        BlueprintEditor::from_graph_data(&f.document.definition.graphs[0].data).unwrap();
    assert!(
        inspector_schema::choices(
            stale_editor.node(f.node).unwrap(),
            inspector_schema::Field::LibraryContext,
            &context,
        )
        .is_empty(),
        "the unbound projection must not supply choices for the newly bound author node"
    );
    let editor = BlueprintEditor::from_graph_data(&document.definition.graphs[0].data).unwrap();
    let author = editor.node(f.node).unwrap();
    let choices =
        inspector_schema::choices(author, inspector_schema::Field::LibraryContext, &context);
    assert_eq!(
        choices
            .iter()
            .map(|choice| choice.value.clone())
            .collect::<Vec<_>>(),
        vec![
            SemanticValue::Null,
            context_value(f.first),
            context_value(f.second)
        ]
    );
    context.library_bindings.as_mut().unwrap().host_kind = LibraryHostKind::Prefab;
    assert_eq!(
        inspector_schema::choices(author, inspector_schema::Field::LibraryContext, &context).len(),
        1
    );
    context.library_bindings = None;
    assert_eq!(
        inspector_schema::choices(author, inspector_schema::Field::LibraryContext, &context).len(),
        1
    );
}
#[test]
fn animator_abstract_context_full_sparse_cancel_noop_and_inverse_preserve_exact_document() {
    let f = animator_fixture();
    let (bytes, state) = working(&f);
    let action = request(&f, 0, context_value(f.first));
    let prepared = state.prepare_action(f.asset, 0, &action).unwrap().unwrap();
    assert_eq!(
        state.encode(),
        bytes,
        "preparing then discarding a choice cannot change authority"
    );
    let applied = state.transition(&prepared.delta, false).unwrap();
    let full = BlueprintLibraryProjectAdapter::new()
        .apply_action(f.asset, &bytes, 0, &action)
        .unwrap();
    assert_eq!(applied.encode(), full.bytes);
    assert_eq!(
        applied.transition(&prepared.delta, true).unwrap().encode(),
        bytes
    );
    let same = request(&f, 1, context_value(f.first));
    let no_op = applied.prepare_action(f.asset, 1, &same).unwrap().unwrap();
    assert!(applied.is_noop_action(f.asset, 1, &same, &no_op).unwrap());
    let bad = request(&f, 0, context_value(f.instance));
    assert!(state.prepare_action(f.asset, 0, &bad).is_err());
    assert_eq!(state.encode(), bytes);
}

/// Author-only fixture: the complete foreign interface is frozen compile input;
/// no runtime receiver is manufactured from its resource binding.
fn public_property_fixture(write: bool) -> (Fixture, ImportId) {
    let mut f = fixture();
    let mut library = (*f.entry.library).clone();
    let spec = &mut library.functions[0];
    spec.host_context = Some(HostContextSpec::UiPublicPropertyNumber);
    spec.parameters.clear();
    spec.inputs.clear();
    spec.outputs.clear();
    if write {
        spec.effect = CallableEffect::Write;
        spec.call_kind = CallableKind::Task;
        spec.query_epoch = QueryEpoch::None;
        spec.capabilities = vec!["ui.public_property.write".into()];
        spec.inputs.push(CallablePortSpec {
            key: "value".into(),
            name: "数值".into(),
            value_type: ScalarType::Number,
            default: None,
            constraints: ScalarConstraints::None,
        });
    } else {
        spec.effect = CallableEffect::Query;
        spec.call_kind = CallableKind::Function;
        spec.query_epoch = QueryEpoch::HostEpoch;
        spec.capabilities = vec!["ui.public_property.read".into()];
        spec.outputs.push(CallablePortSpec {
            key: "value".into(),
            name: "数值".into(),
            value_type: ScalarType::Number,
            default: None,
            constraints: ScalarConstraints::None,
        });
    }
    let function_id = spec.id.clone();
    f.entry.reference.identity.contract_digest =
        cell_blueprint_function::contract_digest(&library, &function_id).unwrap();
    f.entry.library = Arc::new(library);
    let definition = &mut f.document.definition;
    definition.library_imports.clear();
    definition.graphs[0].data = Default::default();
    let graph = definition.graphs[0].id;
    f.node = create_call(definition, graph, f.entry.clone(), [40., 30.]).unwrap();
    let import = cell_id::SystemIdGenerator.generate();
    let output = PortDeclaration {
        id: cell_id::SystemIdGenerator.generate(),
        name: "value".into(),
        data_type: PinType::Number,
    };
    definition.imports.push(InterfaceImport {
        id: import,
        name: "真实 UI 公开变量".into(),
        binding: f.resource,
        signature: PublicInterfaceSignature {
            required_library_types: vec![],
            required_import_types: vec![],
            declaration_source: None,
            required_types: vec![],
            qualified: QualifiedInterface {
                project: cell_id::SystemIdGenerator.next_raw(),
                owner_asset: cell_id::SystemIdGenerator.next_raw(),
                definition: cell_id::SystemIdGenerator.generate(),
                export: cell_id::SystemIdGenerator.generate(),
            },
            kind: InterfaceKind::Property,
            inputs: if write {
                vec![PortDeclaration {
                    id: cell_id::SystemIdGenerator.generate(),
                    ..output.clone()
                }]
            } else {
                vec![]
            },
            outputs: vec![output],
        },
    });
    f.document.validate(Default::default()).unwrap();
    (f, import)
}

#[test]
fn public_property_context_uses_exact_import_formal_delta_noop_undo_and_codec_reopen() {
    let (f, import) = public_property_fixture(true);
    let (bytes, state) = working(&f);
    let action = request(&f, 0, public_context_value(import));
    let prepared = state.prepare_action(f.asset, 0, &action).unwrap().unwrap();
    assert_eq!(
        state.encode(),
        bytes,
        "cancelled preparation keeps original author bytes"
    );
    assert!(!prepared.diff.changes.is_empty());
    assert!(
        serde_json::to_string(&prepared.diff)
            .unwrap()
            .contains(&import.to_string())
    );
    let applied = state.transition(&prepared.delta, false).unwrap();
    let decoded = library_document::decode_library(&applied.encode()).unwrap();
    let NodeProperty::LibraryCall(call) = &decoded.definition.graphs[0].data.nodes[0].property
    else {
        panic!()
    };
    assert_eq!(
        call.context_target,
        Some(LibraryContextTarget::PublicInterface { import })
    );
    assert_eq!(
        decoded.definition.graphs[0].data.nodes[0].pins,
        node(&f).pins
    );
    assert_eq!(decoded.definition.imports, f.document.definition.imports);
    let unchanged = applied
        .prepare_action(f.asset, 1, &request(&f, 1, public_context_value(import)))
        .unwrap()
        .unwrap();
    assert!(unchanged.diff.changes.is_empty());
    assert!(unchanged.reverse_diff.changes.is_empty());
    let undone = applied.transition(&prepared.delta, true).unwrap();
    assert_eq!(undone.encode(), bytes);
    let redone = undone.transition(&prepared.delta, false).unwrap();
    assert_eq!(redone.encode(), applied.encode());
    // A newly opened author state carries exactly the same selected import and pin identities.
    let reopened =
        crate::program_adapter::incremental::open_library(f.asset, &redone.encode(), vec![])
            .unwrap()
            .unwrap();
    assert_eq!(reopened.encode(), redone.encode());
}

#[test]
fn public_property_inspector_needs_ui_resource_metadata_and_rejects_readonly_write() {
    let (mut f, import) = public_property_fixture(true);
    let graph = f.document.definition.graphs[0].id;
    let editor = BlueprintEditor::from_graph_data(&f.document.definition.graphs[0].data).unwrap();
    let author = editor.node(f.node).unwrap();
    let mut context = inspector_schema::InspectorContext {
        document: f.asset.into_raw(),
        graph: GraphTarget::Definition {
            definition: f.document.definition.id,
            graph,
        },
        definition: Arc::new(f.document.definition.clone()),
        host_specs: vec![],
        library_bindings: None,
    };
    let choices =
        inspector_schema::choices(author, inspector_schema::Field::LibraryContext, &context);
    assert_eq!(choices.len(), 1);
    context.library_bindings = Some(library_document::library_binding_context(&f.document));
    let choices =
        inspector_schema::choices(author, inspector_schema::Field::LibraryContext, &context);
    assert!(
        choices
            .iter()
            .any(|choice| choice.value == public_context_value(import))
    );
    assert!(
        !choices
            .iter()
            .any(|choice| choice.value == context_value(f.first))
    );
    f.document.definition.imports[0].signature.inputs.clear();
    context.definition = Arc::new(f.document.definition.clone());
    assert_eq!(
        inspector_schema::choices(author, inspector_schema::Field::LibraryContext, &context).len(),
        1
    );
    let (bytes, state) = working(&f);
    assert!(
        state
            .prepare_action(f.asset, 0, &request(&f, 0, public_context_value(import)))
            .is_err()
    );
    assert_eq!(state.encode(), bytes);
    assert!(
        state
            .prepare_action(f.asset, 0, &request(&f, 0, context_value(f.first)))
            .is_err()
    );
}

#[test]
fn public_property_placeholder_compilation_rejects_missing_import_context() {
    let (f, _) = public_property_fixture(false);
    let result = resolve_call(
        &f.document.definition,
        node(&f),
        &[f.entry.clone()],
        &BTreeMap::new(),
    );
    assert!(result.unwrap_err().contains("尚未配置"));
}

#[test]
fn public_property_compiled_call_keeps_receiver_handle_outside_scalar_parameters_and_copy_remaps_import()
 {
    let (mut f, import) = public_property_fixture(false);
    let NodeProperty::LibraryCall(property) =
        &mut f.document.definition.graphs[0].data.nodes[0].property
    else {
        panic!()
    };
    property.context_target = Some(LibraryContextTarget::PublicInterface { import });
    let compiled = resolve_call(
        &f.document.definition,
        node(&f),
        &[f.entry.clone()],
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(compiled.public_context_import(), Some(import));
    assert_eq!(compiled.context_target(), None);
    assert_eq!(
        compiled.input_types().get("public_target"),
        Some(&blueprint::ValueType::Handle)
    );
    assert!(compiled.spec().inputs.is_empty());
    assert!(compiled.spec().parameters.is_empty());
    let source: EmbeddedBehavior<cell_project::ProjectDomainAssetReference, BindingId> =
        EmbeddedBehavior {
            definition: f.document.definition.clone(),
            slot: BehaviorSlot::default(),
        };
    let map = BehaviorIdentityMap::for_namespace(
        cell_id::SystemIdGenerator.next_raw(),
        &source.definition,
    )
    .unwrap();
    let copied = map.apply(&source).unwrap();
    let NodeProperty::LibraryCall(property) = &copied.definition.graphs[0].data.nodes[0].property
    else {
        panic!()
    };
    assert_eq!(
        property.context_target,
        Some(LibraryContextTarget::PublicInterface {
            import: map.imports[&import]
        })
    );
    assert_eq!(
        copied.definition.imports[0].signature,
        f.document.definition.imports[0].signature
    );
    assert_ne!(copied.definition.imports[0].id, import);
    assert_ne!(copied.definition.imports[0].binding, f.resource);
}

#[test]
fn library_override_noop_proofs_require_current_body_request_and_exact_field() {
    let f = fixture();
    let (bytes, state) = working(&f);
    for (property, field, value) in [
        ("blueprint.library_input", f.input.to_string(), 7.),
        ("blueprint.library_parameter", f.parameter.to_string(), 0.25),
    ] {
        let mut action = request(&f, 0, context_value(f.first));
        action.arguments.insert(
            name("blueprint.property_name"),
            SemanticValue::Text(property.into()),
        );
        // Parameter and input IDs share the same wire text, but their owning
        // callable field inventories must still be checked by the reducer.
        let value = SemanticValue::Object(BTreeMap::from([
            (name("library.field"), SemanticValue::Text(field.clone())),
            (name("library.value"), SemanticValue::Number(value)),
        ]));
        action
            .arguments
            .insert(name("blueprint.property_value"), value.clone());
        let mut proof = state.prepare_action(f.asset, 0, &action).unwrap().unwrap();
        assert!(proof.diff.changes.is_empty());
        assert!(proof.reverse_diff.changes.is_empty());
        assert!(state.is_noop_action(f.asset, 0, &action, &proof).unwrap());
        assert!(state.transition(&proof.delta, false).is_err());
        assert!(state.transition(&proof.delta, true).is_err());
        assert!(state.is_noop_action(f.asset, 1, &action, &proof).is_err());
        let mut other_request = action.clone();
        other_request.request_id = cell_id::SystemIdGenerator.generate();
        assert!(
            !state
                .is_noop_action(f.asset, 0, &other_request, &proof)
                .unwrap()
        );
        let mut changed = action.clone();
        let SemanticValue::Object(values) = changed
            .arguments
            .get_mut(&name("blueprint.property_value"))
            .unwrap()
        else {
            unreachable!()
        };
        values.insert(name("library.value"), SemanticValue::Number(42.));
        assert!(!state.is_noop_action(f.asset, 0, &changed, &proof).unwrap());
        let mut foreign = action.clone();
        let SemanticValue::Object(values) = foreign
            .arguments
            .get_mut(&name("blueprint.property_value"))
            .unwrap()
        else {
            unreachable!()
        };
        values.insert(
            name("library.field"),
            SemanticValue::Text(cell_id::SystemIdGenerator.generate::<PortId>().to_string()),
        );
        assert!(state.prepare_action(f.asset, 0, &foreign).is_err());
        let original_delta = proof.delta.clone();
        proof.delta["library_override_noop"]["arguments_digest"] = serde_json::json!("forged");
        assert!(!state.is_noop_action(f.asset, 0, &action, &proof).unwrap());
        proof.delta = original_delta;
        proof.delta["library_override_noop"]["revision"] = serde_json::json!(1);
        assert!(!state.is_noop_action(f.asset, 0, &action, &proof).unwrap());
        assert_eq!(state.encode(), bytes);
    }
}

#[test]
fn library_override_noop_respects_canonical_zero_and_reports_real_author_change() {
    let mut f = fixture();
    let NodeProperty::LibraryCall(call) = &mut f.document.definition.graphs[0]
        .data
        .nodes
        .iter_mut()
        .find(|node| node.id == f.node)
        .unwrap()
        .property
    else {
        unreachable!()
    };
    call.input_overrides
        .insert(f.input, AuthorValue::Number(0.));
    let (bytes, state) = working(&f);
    let mut action = request(&f, 0, override_value(f.input, SemanticValue::Number(-0.0)));
    action.arguments.insert(
        name("blueprint.property_name"),
        SemanticValue::Text("blueprint.library_input".into()),
    );
    // The established descriptor-bound normalization deliberately canonicalizes
    // every library Number zero before the owning reducer stores an override.
    // A negative-zero request therefore preserves this canonical +0.0 body.
    let canonical = f.document.definition.library_imports[0].library.functions[0].inputs[0]
        .constraints
        .validate_value(ScalarType::Number, &ScalarValue::Number(-0.0))
        .unwrap();
    let ScalarValue::Number(canonical) = canonical else {
        unreachable!()
    };
    assert_eq!(canonical.to_bits(), 0.0_f64.to_bits());
    let no_op = state.prepare_action(f.asset, 0, &action).unwrap().unwrap();
    assert!(state.is_noop_action(f.asset, 0, &action, &no_op).unwrap());
    assert!(no_op.diff.changes.is_empty());
    assert!(no_op.reverse_diff.changes.is_empty());
    assert!(state.transition(&no_op.delta, false).is_err());
    assert_eq!(state.encode(), bytes);

    // An actual normalized value change remains a real reversible author edit,
    // with a complete nonempty semantic receipt rather than a no-op claim.
    action.request_id = cell_id::SystemIdGenerator.generate();
    action.arguments.insert(
        name("blueprint.property_value"),
        override_value(f.input, SemanticValue::Number(1.0)),
    );
    let changed = state.prepare_action(f.asset, 0, &action).unwrap().unwrap();
    assert!(!state.is_noop_action(f.asset, 0, &action, &changed).unwrap());
    assert!(!changed.diff.changes.is_empty());
    assert!(!changed.reverse_diff.changes.is_empty());
    let applied = state.transition(&changed.delta, false).unwrap();
    assert_ne!(applied.encode(), bytes);
    assert_eq!(
        applied.transition(&changed.delta, true).unwrap().encode(),
        bytes
    );
    assert_eq!(state.encode(), bytes);
}

#[test]
fn c3c_external_public_number_tasks_require_exact_profile_source_and_public_import() {
    // These are declared compiler inputs. The real sealed package/Project/run is
    // exercised by the opt-in App Number fixture, not manufactured by this unit.
    for write in [false, true] {
        let (mut f, public_import) = public_property_fixture(write);
        let mut library = (*f.entry.library).clone();
        let spec = &mut library.functions[0];
        spec.effect = CallableEffect::Write;
        spec.call_kind = CallableKind::Task;
        spec.query_epoch = QueryEpoch::None;
        let function = spec.id.clone();
        f.entry.reference.identity.contract_digest =
            cell_blueprint_function::contract_digest(&library, &function).unwrap();
        f.entry.library = Arc::new(library);
        f.entry.reference.implementation = ImplementationRef::Wasm {
            package_digest: format!("sha256:{}", "2".repeat(64)),
            module_digest: format!("sha256:{}", "3".repeat(64)),
            entry_key: 0,
            abi_version: 1,
            profile: PUBLIC_NUMBER_TASK_WASM_PROFILE.into(),
        };
        let source = LibraryPackageSource {
            project: cell_id::SystemIdGenerator.next_raw(),
            asset: cell_id::SystemIdGenerator.next_raw(),
            revision: cell_id::SystemIdGenerator.next_raw(),
        };
        f.entry.package_source = Some(source);
        let definition = &mut f.document.definition;
        definition.library_imports.clear();
        definition.graphs[0].data = Default::default();
        let graph = definition.graphs[0].id;
        f.node = create_call(definition, graph, f.entry.clone(), [40., 30.]).unwrap();
        let NodeProperty::LibraryCall(property) = &mut definition.graphs[0].data.nodes[0].property
        else {
            panic!("formal library call required")
        };
        property.context_target = Some(LibraryContextTarget::PublicInterface {
            import: public_import,
        });
        let before = f.document.clone();
        let compiled = resolve_call(
            &f.document.definition,
            node(&f),
            &[f.entry.clone()],
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(compiled.reference(), &f.entry.reference);
        assert_eq!(compiled.package_source(), Some(source));
        assert_eq!(compiled.public_context_import(), Some(public_import));
        assert_eq!(compiled.context_target(), None);
        assert_eq!(
            compiled.input_types()["public_target"],
            blueprint::ValueType::Handle
        );
        assert_eq!(f.document, before, "resolution never changes author state");

        let mut other_source = f.entry.clone();
        other_source.package_source.as_mut().unwrap().revision =
            cell_id::SystemIdGenerator.next_raw();
        assert!(
            resolve_call(
                &f.document.definition,
                node(&f),
                &[other_source],
                &BTreeMap::new(),
            )
            .unwrap_err()
            .contains("精确实现不可用"),
            "a same-digest entry from another source cannot replace this package"
        );
        let mut missing_source = f.document.clone();
        missing_source.definition.library_imports[0].package_source = None;
        assert!(
            resolve_call(
                &missing_source.definition,
                &missing_source.definition.graphs[0].data.nodes[0],
                &[f.entry.clone()],
                &BTreeMap::new(),
            )
            .is_err()
        );
        let mut wrong_context = f.document.clone();
        let NodeProperty::LibraryCall(property) =
            &mut wrong_context.definition.graphs[0].data.nodes[0].property
        else {
            unreachable!()
        };
        property.context_target = Some(LibraryContextTarget::Binding { binding: f.first });
        assert!(
            resolve_call(
                &wrong_context.definition,
                &wrong_context.definition.graphs[0].data.nodes[0],
                &[f.entry.clone()],
                &BTreeMap::new(),
            )
            .is_err(),
            "an external Number Task cannot acquire bound-object context"
        );
        let mut wrong_profile = f.entry.clone();
        let ImplementationRef::Wasm { profile, .. } = &mut wrong_profile.reference.implementation
        else {
            unreachable!()
        };
        *profile = SCALAR_WASM_PROFILE.into();
        assert!(
            wrong_profile.validate().is_err(),
            "other profiles cannot borrow Number authority"
        );
    }
}

#[test]
fn c3d_external_animator_tasks_require_exact_profile_source_and_binding_context() {
    for seek in [false, true] {
        let mut f = animator_fixture();
        let mut library = (*f.entry.library).clone();
        let spec = &mut library.functions[0];
        spec.id = if seek { "seek_seconds" } else { "read_seconds" }.into();
        spec.effect = CallableEffect::Write;
        spec.call_kind = CallableKind::Task;
        spec.query_epoch = QueryEpoch::None;
        spec.parameters.clear();
        spec.errors.clear();
        spec.capabilities = vec![
            if seek {
                "animator.seek"
            } else {
                "animator.get_phase"
            }
            .into(),
        ];
        if !seek {
            spec.inputs.clear();
            spec.outputs = vec![CallablePortSpec {
                key: "seconds".into(),
                name: "Seconds".into(),
                value_type: ScalarType::Number,
                default: None,
                constraints: ScalarConstraints::None,
            }];
        }
        let function = spec.id.clone();
        f.entry.reference.identity.function_id = function.clone();
        f.entry.reference.identity.contract_digest =
            cell_blueprint_function::contract_digest(&library, &function).unwrap();
        f.entry.library = Arc::new(library);
        f.entry.reference.implementation = ImplementationRef::Wasm {
            package_digest: format!("sha256:{}", "2".repeat(64)),
            module_digest: format!("sha256:{}", "3".repeat(64)),
            entry_key: 0,
            abi_version: 1,
            profile: ANIMATOR_TASK_WASM_PROFILE.into(),
        };
        let source = LibraryPackageSource {
            project: cell_id::SystemIdGenerator.next_raw(),
            asset: cell_id::SystemIdGenerator.next_raw(),
            revision: cell_id::SystemIdGenerator.next_raw(),
        };
        f.entry.package_source = Some(source);
        let definition = &mut f.document.definition;
        definition.library_imports.clear();
        definition.graphs[0].data = Default::default();
        let graph = definition.graphs[0].id;
        f.node = create_call(definition, graph, f.entry.clone(), [40., 30.]).unwrap();
        set_target(&mut f.document, f.node, Some(f.first));
        let before = f.document.clone();
        let compiled = resolve_call(
            &f.document.definition,
            node(&f),
            &[f.entry.clone()],
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(compiled.reference(), &f.entry.reference);
        assert_eq!(compiled.package_source(), Some(source));
        assert_eq!(compiled.context_target(), Some(f.first));
        assert_eq!(compiled.public_context_import(), None);
        assert_eq!(f.document, before);

        let mut foreign = f.entry.clone();
        foreign.package_source.as_mut().unwrap().revision = cell_id::SystemIdGenerator.next_raw();
        assert!(
            resolve_call(
                &f.document.definition,
                node(&f),
                &[foreign],
                &BTreeMap::new(),
            )
            .unwrap_err()
            .contains("精确实现不可用")
        );
        let mut no_source_document = f.document.clone();
        no_source_document.definition.library_imports[0].package_source = None;
        let mut no_source_entry = f.entry.clone();
        no_source_entry.package_source = None;
        assert!(
            resolve_call(
                &no_source_document.definition,
                &no_source_document.definition.graphs[0].data.nodes[0],
                &[no_source_entry],
                &BTreeMap::new(),
            )
            .is_err()
        );
        let mut public_target = f.document.clone();
        let NodeProperty::LibraryCall(property) =
            &mut public_target.definition.graphs[0].data.nodes[0].property
        else {
            unreachable!()
        };
        property.context_target = Some(LibraryContextTarget::PublicInterface {
            import: cell_id::SystemIdGenerator.generate(),
        });
        assert!(
            resolve_call(
                &public_target.definition,
                &public_target.definition.graphs[0].data.nodes[0],
                &[f.entry.clone()],
                &BTreeMap::new(),
            )
            .is_err()
        );
        let mut wrong_profile = f.entry.clone();
        let ImplementationRef::Wasm { profile, .. } = &mut wrong_profile.reference.implementation
        else {
            unreachable!()
        };
        *profile = PUBLIC_NUMBER_TASK_WASM_PROFILE.into();
        assert!(wrong_profile.validate().is_err());
    }
}
