use blueprint_definition::{function_library::*, *};
use cell_id::{IdGenerator, IdGeneratorExt, NamespacedIdGenerator, SequenceIdGenerator};
use std::collections::BTreeMap;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;

const LEGACY_CALLABLE: &str = r#"{"id":"probe","version":"1.0.0","name":"Probe","category":"Test","description":"","effect":"compute","call_kind":"function","determinism":"input_deterministic","query_epoch":"none","state_model":"invocation","inputs":[],"parameters":[],"outputs":[],"capabilities":[],"errors":[]}"#;

fn bound_library() -> LibrarySpec {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    let mut function: CallableSpec = serde_json::from_str(LEGACY_CALLABLE).unwrap();
    function.host_context = Some(HostContextSpec::BoundObject {
        object_kind: HostContextObjectKind::UiWidget,
    });
    function.effect = CallableEffect::Query;
    function.determinism = CallableDeterminism::Unspecified;
    function.query_epoch = QueryEpoch::HostEpoch;
    function.capabilities = vec!["ui.get_value".into()];
    function.outputs.push(CallablePortSpec {
        key: "value".into(),
        name: "Value".into(),
        value_type: ScalarType::Number,
        default: None,
        constraints: ScalarConstraints::None,
    });
    library.functions = vec![function];
    library
}
fn fixture() -> (BlueprintDefinition, BindingId) {
    let mut ids = SequenceIdGenerator::new(91_200_000);
    let library = bound_library();
    let mut definition = BlueprintDefinition::new(ids.generate());
    let binding = ids.generate();
    definition.bindings.push(BindingDeclaration {
        id: binding,
        name: "Number target".into(),
        kind: BindingKind::LocalTarget,
    });
    let import = ids.generate();
    definition.library_imports.push(LibraryImport {
        id: import,
        reference_owner: None,
        package_source: None,
        callables: vec![ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id: "probe".into(),
                contract_version: "1.0.0".into(),
                contract_digest: format!("sha256:{}", "1".repeat(64)),
            },
            implementation: ImplementationRef::Builtin {
                implementation_release: "test-ui-context-1".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            },
        }],
        library,
    });
    let mut node = NodeData::new(ids.generate(), NodeTemplate::LibraryCall);
    node.property = NodeProperty::LibraryCall(LibraryCallProperty {
        import: Some(import),
        function_id: "probe".into(),
        context_target: Some(LibraryContextTarget::Binding { binding }),
        ..Default::default()
    });
    let graph = ids.generate();
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Host query".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    node.dynamic_pins = node_signature(&definition, graph, &node, &[]).unwrap();
    node.pins = node
        .dynamic_pins
        .iter()
        .map(|pin| NamespacedIdGenerator::new(*node.id.as_raw()).derive(format!("pin/{}", pin.id)))
        .collect();
    definition.graphs[0].data.push_node(node, [0., 0.]);
    (definition, binding)
}
fn property(definition: &BlueprintDefinition) -> &LibraryCallProperty {
    let NodeProperty::LibraryCall(property) = &definition.graphs[0].data.nodes[0].property else {
        panic!()
    };
    property
}
fn property_mut(definition: &mut BlueprintDefinition) -> &mut LibraryCallProperty {
    let NodeProperty::LibraryCall(property) = &mut definition.graphs[0].data.nodes[0].property
    else {
        panic!()
    };
    property
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn optional_context_none_preserves_exact_legacy_bytes() {
    let old: CallableSpec = serde_json::from_str(LEGACY_CALLABLE).unwrap();
    assert_eq!(old.host_context, None);
    assert_eq!(serde_json::to_string(&old).unwrap(), LEGACY_CALLABLE);
    let with_null = LEGACY_CALLABLE.replacen("\"inputs\":", "\"host_context\":null,\"inputs\":", 1);
    let parsed: CallableSpec = serde_json::from_str(&with_null).unwrap();
    assert_eq!(parsed, old);
    assert_eq!(serde_json::to_string(&parsed).unwrap(), LEGACY_CALLABLE);
    const OLD_PROPERTY: &str =
        r#"{"import":null,"function_id":"","input_overrides":{},"parameter_overrides":{}}"#;
    let property: LibraryCallProperty = serde_json::from_str(OLD_PROPERTY).unwrap();
    assert_eq!(property.context_target, None);
    assert_eq!(serde_json::to_string(&property).unwrap(), OLD_PROPERTY);
    let with_null = OLD_PROPERTY.replacen(
        "\"input_overrides\":",
        "\"context_target\":null,\"input_overrides\":",
        1,
    );
    assert_eq!(
        serde_json::from_str::<LibraryCallProperty>(&with_null).unwrap(),
        property
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn context_wire_is_strict_object_tag_category_and_duplicate_checked() {
    let valid = r#"{"kind":"bound_object","object_kind":"ui_widget"}"#;
    let parsed: HostContextSpec = serde_json::from_str(valid).unwrap();
    assert_eq!(serde_json::to_string(&parsed).unwrap(), valid);
    for raw in [
        r#"["bound_object","ui_widget"]"#,
        r#""ui_widget""#,
        r#"{"kind":"self","object_kind":"ui_widget"}"#,
        r#"{"kind":"bound_object","object_kind":"entity"}"#,
        r#"{"kind":"bound_object","object_kind":"ui_widget","extra":0}"#,
        r#"{"kind":"bound_object","kind":"bound_object","object_kind":"ui_widget"}"#,
        r#"{"kind":"bound_object","object_kind":"ui_widget","object_kind":"ui_widget"}"#,
    ] {
        assert!(
            serde_json::from_str::<HostContextSpec>(raw).is_err(),
            "{raw}"
        );
    }
    let binding: BindingId = "bpbinding:12345678-1234-4234-8234-123456789abc"
        .parse()
        .unwrap();
    let target = LibraryContextTarget::Binding { binding };
    let raw = serde_json::to_string(&target).unwrap();
    assert_eq!(
        serde_json::from_str::<LibraryContextTarget>(&raw).unwrap(),
        target
    );
    for invalid in [
        raw.replace("\"binding\"", "\"self\""),
        format!(r#"{{"kind":"binding","binding":"{binding}","binding":"{binding}"}}"#),
        format!(r#"{{"kind":"binding","kind":"binding","binding":"{binding}"}}"#),
        format!(r#"{{"kind":"binding","binding":"{binding}","object":"widget"}}"#),
        format!(r#"["binding","{binding}"]"#),
        format!(r#""{binding}""#),
    ] {
        assert!(
            serde_json::from_str::<LibraryContextTarget>(&invalid).is_err(),
            "{invalid}"
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn callable_bound_context_requires_number_query_or_write_and_correct_epoch() {
    let library = bound_library();
    library.validate(Default::default()).unwrap();
    let mut write = library.clone();
    let function = &mut write.functions[0];
    function.effect = CallableEffect::Write;
    function.query_epoch = QueryEpoch::None;
    function.capabilities = vec!["ui.set_value".into()];
    function.inputs = std::mem::take(&mut function.outputs);
    write.validate(Default::default()).unwrap();
    let mut bad = library.clone();
    bad.functions[0].effect = CallableEffect::Compute;
    assert!(bad.validate(Default::default()).is_err());
    let mut bad = library.clone();
    bad.functions[0].call_kind = CallableKind::Task;
    assert!(bad.validate(Default::default()).is_err());
    let mut bad = library.clone();
    bad.functions[0].query_epoch = QueryEpoch::None;
    assert!(bad.validate(Default::default()).is_err());
    let mut bad = write.clone();
    bad.functions[0].query_epoch = QueryEpoch::HostEpoch;
    assert!(bad.validate(Default::default()).is_err());
    let mut bad = library.clone();
    bad.functions[0].capabilities.clear();
    assert!(bad.validate(Default::default()).is_err());
    for ty in [
        ScalarType::Boolean,
        ScalarType::Integer,
        ScalarType::Number32,
        ScalarType::String,
        ScalarType::Bytes,
        ScalarType::Color,
        ScalarType::Vector,
    ] {
        let mut bad = library.clone();
        bad.functions[0].outputs[0].value_type = ty;
        assert!(bad.validate(Default::default()).is_err(), "{ty:?}");
        let mut bad = write.clone();
        bad.functions[0].parameters = vec![CallableParameterSpec {
            key: "setting".into(),
            name: "Setting".into(),
            value_type: ty,
            default: None,
            constraints: ScalarConstraints::None,
        }];
        assert!(
            bad.validate(Default::default()).is_err(),
            "parameter {ty:?}"
        );
    }
    let mut bad = write.clone();
    bad.functions[0].inputs[0].default = Some(AuthorValue::Number(f64::NAN));
    assert!(bad.validate(Default::default()).is_err());
    let mut bad = library.clone();
    bad.functions[0].outputs[0].constraints = ScalarConstraints::Number {
        min: Some(2.),
        max: Some(1.),
    };
    assert!(bad.validate(Default::default()).is_err());
    for profile in [SCALAR_WASM_PROFILE, BUFFER_WASM_PROFILE, TYPED_WASM_PROFILE] {
        assert!(
            validate_wasm_callable_in_library(&library, &library.functions[0], profile).is_err()
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn author_target_uses_real_local_binding_and_unconfigured_call_is_saveable() {
    let (mut definition, binding) = fixture();
    definition.validate(Default::default()).unwrap();
    definition
        .validate_library_context_target(property(&definition))
        .unwrap();
    property_mut(&mut definition).context_target = None;
    definition.validate(Default::default()).unwrap();
    let bytes = serde_json::to_vec(&definition).unwrap();
    let mut restored: BlueprintDefinition = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(restored, definition);
    property_mut(&mut restored).context_target = Some(LibraryContextTarget::Binding { binding });
    restored.bindings.clear();
    assert!(
        restored.validate(Default::default()).is_err(),
        "deleting a referenced binding cannot silently retarget"
    );
    let (mut bad, _) = fixture();
    bad.bindings[0].kind = BindingKind::Resource;
    assert!(bad.validate(Default::default()).is_err());
    let (mut bad, _) = fixture();
    bad.library_imports[0].library.functions[0].host_context = None;
    assert!(
        bad.validate(Default::default()).is_err(),
        "ordinary call cannot carry a hidden binding target"
    );
    let (mut bad, _) = fixture();
    let mut foreign = SequenceIdGenerator::new(98_000_000);
    property_mut(&mut bad).context_target = Some(LibraryContextTarget::Binding {
        binding: foreign.generate(),
    });
    assert!(bad.validate_library_context_target(property(&bad)).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn library_requirements_context_target_is_ui_widget_not_ui_instance_or_other_family() {
    let (definition, binding) = fixture();
    let mut requirements = LibraryRequirements::<u64> {
        host_kind: LibraryHostKind::Ui,
        bindings: BTreeMap::from([(
            binding,
            BindingRequirement::Local {
                object_kind: ObjectKind::UiWidget,
            },
        )]),
    };
    requirements
        .validate(&definition, Default::default())
        .unwrap();
    requirements.bindings.insert(
        binding,
        BindingRequirement::Local {
            object_kind: ObjectKind::UiInstance,
        },
    );
    assert!(
        requirements
            .validate(&definition, Default::default())
            .is_err()
    );
    requirements.host_kind = LibraryHostKind::Scene;
    requirements.bindings.insert(
        binding,
        BindingRequirement::Local {
            object_kind: ObjectKind::Entity,
        },
    );
    assert!(
        requirements
            .validate(&definition, Default::default())
            .is_err()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn complete_copy_remaps_target_with_its_declared_binding_and_rejects_missing_mapping() {
    let (definition, binding) = fixture();
    let embedded = EmbeddedBehavior {
        definition,
        slot: BehaviorSlot {
            targets: BTreeMap::from([(binding, 7u64)]),
            resources: BTreeMap::<BindingId, u64>::new(),
            initial_values: BTreeMap::new(),
        },
    };
    embedded.validate(Default::default()).unwrap();
    let mut ids = SequenceIdGenerator::new(99_000_000);
    let mapping = BehaviorIdentityMap::for_namespace(ids.next_raw(), &embedded.definition).unwrap();
    let copied = mapping.apply(&embedded).unwrap();
    let mapped = mapping.bindings[&binding];
    assert_ne!(binding, mapped);
    assert_eq!(
        property(&copied.definition).context_target,
        Some(LibraryContextTarget::Binding { binding: mapped })
    );
    assert_eq!(copied.slot.targets.get(&mapped), Some(&7));
    assert!(!copied.slot.targets.contains_key(&binding));
    assert_eq!(
        copied.definition.library_imports[0].library.functions[0].host_context,
        embedded.definition.library_imports[0].library.functions[0].host_context
    );
    let mut incomplete = mapping;
    incomplete.bindings.remove(&binding);
    assert!(incomplete.apply(&embedded).is_err());
}

fn animator_fixture() -> (BlueprintDefinition, BindingId) {
    let (mut definition, binding) = fixture();
    let function = &mut definition.library_imports[0].library.functions[0];
    function.host_context = Some(HostContextSpec::BoundObject {
        object_kind: HostContextObjectKind::Animator,
    });
    function.capabilities = vec!["animator.get_phase".into()];
    (definition, binding)
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn animator_context_strict_wire_and_exact_object_category_are_explicit() {
    const RAW: &str = r#"{"kind":"bound_object","object_kind":"animator"}"#;
    let context: HostContextSpec = serde_json::from_str(RAW).unwrap();
    assert_eq!(context.bound_object_kind(), Some(ObjectKind::Animator));
    assert_eq!(HostContextObjectKind::Animator.wire_name(), "animator");
    assert_eq!(serde_json::to_string(&context).unwrap(), RAW);
    assert_eq!(
        HostContextObjectKind::UiWidget.object_kind(),
        ObjectKind::UiWidget
    );
    assert_eq!(HostContextObjectKind::UiWidget.wire_name(), "ui_widget");
    for raw in [
        r#"{"kind":"bound_object","object_kind":"Animator"}"#,
        r#"{"kind":"bound_object","object_kind":"scene"}"#,
        r#"{"kind":"bound_object","object_kind":"animator","object_kind":"ui_widget"}"#,
        r#"{"kind":"bound_object","object_kind":"animator","component":1}"#,
    ] {
        assert!(
            serde_json::from_str::<HostContextSpec>(raw).is_err(),
            "{raw}"
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn animator_library_requirement_is_scene_local_animator_and_prefab_is_closed() {
    let (mut definition, binding) = animator_fixture();
    let mut requirements = LibraryRequirements::<u64> {
        host_kind: LibraryHostKind::Scene,
        bindings: BTreeMap::from([(
            binding,
            BindingRequirement::Local {
                object_kind: ObjectKind::Animator,
            },
        )]),
    };
    requirements
        .validate(&definition, Default::default())
        .unwrap();
    for wrong in [
        ObjectKind::UiWidget,
        ObjectKind::Entity,
        ObjectKind::Component,
        ObjectKind::AudioSource,
    ] {
        requirements
            .bindings
            .insert(binding, BindingRequirement::Local { object_kind: wrong });
        assert!(
            requirements
                .validate(&definition, Default::default())
                .is_err(),
            "{wrong:?}"
        );
    }
    requirements.bindings.insert(
        binding,
        BindingRequirement::Local {
            object_kind: ObjectKind::Animator,
        },
    );
    for host in [
        LibraryHostKind::Ui,
        LibraryHostKind::Blueprint,
        LibraryHostKind::Utility,
        LibraryHostKind::Prefab,
    ] {
        requirements.host_kind = host;
        assert!(
            requirements
                .validate(&definition, Default::default())
                .is_err(),
            "{host:?}"
        );
    }
    property_mut(&mut definition).context_target = None;
    // An unconfigured author node is saveable, but cannot authorize a Prefab context.
    definition.validate(Default::default()).unwrap();
    requirements.host_kind = LibraryHostKind::Prefab;
    assert!(
        requirements
            .validate(&definition, Default::default())
            .is_err()
    );
    requirements.host_kind = LibraryHostKind::Scene;
    requirements
        .validate(&definition, Default::default())
        .unwrap();
    property_mut(&mut definition).context_target = Some(LibraryContextTarget::Binding { binding });
    definition.bindings[0].kind = BindingKind::Resource;
    assert!(definition.validate(Default::default()).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn animator_stays_number_function_only_and_all_guest_profiles_remain_closed() {
    let (definition, _) = animator_fixture();
    let library = &definition.library_imports[0].library;
    library.validate(Default::default()).unwrap();
    let mut write = library.clone();
    let function = &mut write.functions[0];
    function.effect = CallableEffect::Write;
    function.query_epoch = QueryEpoch::None;
    function.inputs = std::mem::take(&mut function.outputs);
    function.capabilities = vec!["animator.seek".into()];
    write.validate(Default::default()).unwrap();
    for profile in [SCALAR_WASM_PROFILE, BUFFER_WASM_PROFILE, TYPED_WASM_PROFILE] {
        assert!(
            validate_wasm_callable_in_library(library, &library.functions[0], profile).is_err()
        );
        assert!(validate_wasm_callable_in_library(&write, &write.functions[0], profile).is_err());
    }
    // Both shapes used to bypass the Function-only rule for bound objects.
    for mut task in [library.clone(), write.clone()] {
        let function = &mut task.functions[0];
        function.call_kind = CallableKind::Task;
        function.effect = CallableEffect::Write;
        function.query_epoch = QueryEpoch::None;
        assert_eq!(
            task.validate(Default::default()).unwrap_err().code,
            LibraryErrorCode::InvalidSemantics
        );
    }
    let mut task = library.clone();
    task.functions[0].call_kind = CallableKind::Task;
    assert!(task.validate(Default::default()).is_err());
    for ty in [
        ScalarType::Boolean,
        ScalarType::Integer,
        ScalarType::Number32,
        ScalarType::String,
        ScalarType::Bytes,
        ScalarType::Vector,
    ] {
        let mut bad = library.clone();
        bad.functions[0].outputs[0].value_type = ty;
        assert!(bad.validate(Default::default()).is_err(), "{ty:?}");
    }
    let mut wrong_epoch = write;
    wrong_epoch.functions[0].query_epoch = QueryEpoch::HostEpoch;
    assert!(wrong_epoch.validate(Default::default()).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn animator_text_budget_counts_its_real_wire_kind_and_keeps_ui_budget_unchanged() {
    let ui = bound_library();
    let mut animator = ui.clone();
    animator.functions[0].host_context = Some(HostContextSpec::BoundObject {
        object_kind: HostContextObjectKind::Animator,
    });
    let minimum = |library: &LibrarySpec| {
        (0..2048)
            .find(|&text_bytes| {
                library
                    .validate(LibraryValidationLimits {
                        text_bytes,
                        ..Default::default()
                    })
                    .is_ok()
            })
            .expect("bounded fixture text")
    };
    let ui_minimum = minimum(&ui);
    let animator_minimum = minimum(&animator);
    assert_eq!(
        ui_minimum,
        animator_minimum + "ui_widget".len() - "animator".len()
    );
    let (definition, _) = fixture();
    let ui_import = &definition.library_imports[0];
    let mut animator_import = ui_import.clone();
    animator_import.library.functions[0].host_context = Some(HostContextSpec::BoundObject {
        object_kind: HostContextObjectKind::Animator,
    });
    assert_eq!(ui_import.text_bytes(), animator_import.text_bytes() + 1);
    assert!(
        animator
            .validate(LibraryValidationLimits {
                text_bytes: animator_minimum - 1,
                ..Default::default()
            })
            .is_err()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn animator_definition_copy_preserves_kind_and_remaps_only_author_binding() {
    let (definition, binding) = animator_fixture();
    let embedded = EmbeddedBehavior {
        definition,
        slot: BehaviorSlot {
            targets: BTreeMap::from([(binding, 17u64)]),
            resources: BTreeMap::<BindingId, u64>::new(),
            initial_values: BTreeMap::new(),
        },
    };
    let mut ids = SequenceIdGenerator::new(99_500_000);
    let mapping = BehaviorIdentityMap::for_namespace(ids.next_raw(), &embedded.definition).unwrap();
    let copied = mapping.apply(&embedded).unwrap();
    assert_eq!(
        property(&copied.definition).context_target,
        Some(LibraryContextTarget::Binding {
            binding: mapping.bindings[&binding],
        })
    );
    assert_eq!(
        copied.definition.library_imports[0].library,
        embedded.definition.library_imports[0].library
    );
    assert_eq!(
        copied.definition.library_imports[0].callables,
        embedded.definition.library_imports[0].callables
    );
    assert_eq!(
        copied.slot.targets.get(&mapping.bindings[&binding]),
        Some(&17)
    );
}

#[test]
fn public_number_context_is_strict_distinct_and_number_only() {
    let raw = r#"{"kind":"ui_public_property_number"}"#;
    let context: HostContextSpec = serde_json::from_str(raw).unwrap();
    assert_eq!(context, HostContextSpec::UiPublicPropertyNumber);
    assert_eq!(context.bound_object_kind(), None);
    assert_eq!(serde_json::to_string(&context).unwrap(), raw);
    for bad in [
        r#"["ui_public_property_number"]"#,
        r#"{"kind":"ui_public_property_number","kind":"ui_public_property_number"}"#,
        r#"{"kind":"ui_public_property_number","object_kind":"ui_widget"}"#,
        r#"{"kind":"ui_public_property_number","endpoint_context":{}}"#,
    ] {
        assert!(
            serde_json::from_str::<HostContextSpec>(bad).is_err(),
            "{bad}"
        );
    }
    let mut library = bound_library();
    let read = &mut library.functions[0];
    read.host_context = Some(context);
    read.capabilities = vec!["ui.public_property.read".into()];
    assert!(library.validate(Default::default()).is_ok());
    let mut write = library.functions[0].clone();
    write.id = "write_number".into();
    write.effect = CallableEffect::Write;
    write.call_kind = CallableKind::Task;
    write.query_epoch = QueryEpoch::None;
    write.capabilities = vec!["ui.public_property.write".into()];
    write.inputs = std::mem::take(&mut write.outputs);
    library.functions.push(write);
    assert!(library.validate(Default::default()).is_ok());
    library.functions[1].call_kind = CallableKind::Function;
    assert!(library.validate(Default::default()).is_err());
    library.functions[1].call_kind = CallableKind::Task;
    library.functions[1].inputs[0].value_type = ScalarType::String;
    assert!(library.validate(Default::default()).is_err());
}

fn refresh_public_library_node(definition: &mut BlueprintDefinition) {
    let graph = definition.graphs[0].id;
    let signature =
        node_signature(definition, graph, &definition.graphs[0].data.nodes[0], &[]).unwrap();
    let node = &mut definition.graphs[0].data.nodes[0];
    node.pins = signature
        .iter()
        .map(|pin| NamespacedIdGenerator::new(*node.id.as_raw()).derive(format!("pin/{}", pin.id)))
        .collect();
    node.dynamic_pins = signature;
}
fn public_number_definition(write: bool) -> (BlueprintDefinition, BindingId, ImportId) {
    let (mut definition, binding) = fixture();
    definition.bindings[0].kind = BindingKind::Resource;
    let function = &mut definition.library_imports[0].library.functions[0];
    function.host_context = Some(HostContextSpec::UiPublicPropertyNumber);
    function.capabilities = vec![
        if write {
            "ui.public_property.write"
        } else {
            "ui.public_property.read"
        }
        .into(),
    ];
    if write {
        function.effect = CallableEffect::Write;
        function.call_kind = CallableKind::Task;
        function.query_epoch = QueryEpoch::None;
        function.inputs = std::mem::take(&mut function.outputs);
        function.inputs[0].key = "public_target".into(); // A business key cannot occupy the reserved Host role.
    }
    let mut ids = SequenceIdGenerator::new(99_400_000);
    let import = ids.generate();
    definition.imports.push(InterfaceImport {
        id: import,
        name: "UI Number Property".into(),
        binding,
        signature: PublicInterfaceSignature {
            required_library_types: vec![],
            required_import_types: vec![],
            required_types: vec![],
            declaration_source: None,
            qualified: QualifiedInterface {
                project: ids.next_raw(),
                owner_asset: ids.next_raw(),
                definition: ids.generate(),
                export: ids.generate(),
            },
            kind: InterfaceKind::Property,
            inputs: if write {
                vec![PortDeclaration {
                    id: ids.generate(),
                    name: "Value".into(),
                    data_type: PinType::Number,
                }]
            } else {
                vec![]
            },
            outputs: vec![PortDeclaration {
                id: ids.generate(),
                name: "Value".into(),
                data_type: PinType::Number,
            }],
        },
    });
    property_mut(&mut definition).context_target =
        Some(LibraryContextTarget::PublicInterface { import });
    refresh_public_library_node(&mut definition);
    (definition, binding, import)
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn public_receiver_author_signature_survives_reopen_and_remains_outside_business_ports() {
    for write in [false, true] {
        let (definition, _, _) = public_number_definition(write);
        definition.validate(Default::default()).unwrap();
        let node = &definition.graphs[0].data.nodes[0];
        let receiver = node
            .dynamic_pins
            .iter()
            .find(|pin| pin.id.as_ref() == LIBRARY_PUBLIC_TARGET_PIN)
            .unwrap();
        assert_eq!(receiver.port, None);
        assert_eq!(receiver.data_type, PinType::Handle);
        assert_eq!(receiver.direction, PinDirection::Input);
        assert_eq!(node.dynamic_pins.len(), if write { 4 } else { 2 });
        assert_eq!(
            node.dynamic_pins
                .iter()
                .filter(|pin| pin.port.is_some())
                .count(),
            1
        );
        if write {
            let business = node
                .dynamic_pins
                .iter()
                .find(|pin| pin.port.is_some())
                .unwrap();
            assert_eq!(business.direction, PinDirection::Input);
            assert_eq!(business.data_type, PinType::Number);
            assert_ne!(business.id.as_ref(), LIBRARY_PUBLIC_TARGET_PIN);
        }
        let raw = serde_json::to_vec(&definition).unwrap();
        let restored: BlueprintDefinition = serde_json::from_slice(&raw).unwrap();
        restored.validate(Default::default()).unwrap();
        assert_eq!(restored, definition);
        let mut unconfigured = definition.clone();
        property_mut(&mut unconfigured).context_target = None;
        unconfigured.validate(Default::default()).unwrap();
        assert!(
            unconfigured.graphs[0].data.nodes[0]
                .dynamic_pins
                .iter()
                .any(|pin| pin.id.as_ref() == LIBRARY_PUBLIC_TARGET_PIN)
        );
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn public_receiver_rejects_missing_forged_duplicate_or_reclassified_author_pin() {
    let (definition, _, _) = public_number_definition(false);
    let mut missing = definition.clone();
    let node = &mut missing.graphs[0].data.nodes[0];
    let index = node
        .dynamic_pins
        .iter()
        .position(|pin| pin.id.as_ref() == LIBRARY_PUBLIC_TARGET_PIN)
        .unwrap();
    node.dynamic_pins.remove(index);
    node.pins.remove(index);
    assert!(missing.validate(Default::default()).is_err());
    for mutation in 0..3 {
        let mut bad = definition.clone();
        let receiver = bad.graphs[0].data.nodes[0]
            .dynamic_pins
            .iter_mut()
            .find(|pin| pin.id.as_ref() == LIBRARY_PUBLIC_TARGET_PIN)
            .unwrap();
        match mutation {
            0 => receiver.port = Some(SequenceIdGenerator::new(99_900_000).generate()),
            1 => receiver.data_type = PinType::Number,
            _ => receiver.direction = PinDirection::Output,
        }
        assert!(bad.graphs[0].data.nodes[0].validate().is_err());
        assert!(bad.validate(Default::default()).is_err());
    }
    let mut duplicate = definition.clone();
    let node = &mut duplicate.graphs[0].data.nodes[0];
    let mut forged = node.dynamic_pins[0].clone();
    forged.port = Some(SequenceIdGenerator::new(99_900_001).generate());
    node.dynamic_pins.push(forged);
    node.pins
        .push(SequenceIdGenerator::new(99_900_002).generate());
    assert!(duplicate.validate(Default::default()).is_err());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn public_number_target_requires_an_actual_resource_binding_and_ui_requirement() {
    let (definition, binding, _) = public_number_definition(true);
    let mut requirements = LibraryRequirements::<u64> {
        host_kind: LibraryHostKind::Ui,
        bindings: BTreeMap::from([(
            binding,
            BindingRequirement::Resource {
                resource_kind: ResourceKind::Ui,
                default: None,
            },
        )]),
    };
    requirements
        .validate(&definition, Default::default())
        .unwrap();
    for resource_kind in [
        ResourceKind::Scene,
        ResourceKind::Prefab,
        ResourceKind::Blueprint,
    ] {
        requirements.bindings.insert(
            binding,
            BindingRequirement::Resource {
                resource_kind,
                default: None,
            },
        );
        assert!(
            requirements
                .validate(&definition, Default::default())
                .is_err(),
            "{resource_kind:?}"
        );
    }
    requirements.bindings.insert(
        binding,
        BindingRequirement::Local {
            object_kind: ObjectKind::UiWidget,
        },
    );
    assert!(
        requirements
            .validate(&definition, Default::default())
            .is_err()
    );
    let mut local = definition.clone();
    local.bindings[0].kind = BindingKind::LocalTarget;
    assert!(
        local
            .validate_library_context_target(property(&local))
            .is_err()
    );
    let mut missing = definition.clone();
    missing.bindings.clear();
    assert!(
        missing
            .validate_library_context_target(property(&missing))
            .is_err()
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn public_number_copy_remaps_only_local_import_and_preserves_reserved_receiver_role() {
    let (definition, binding, import) = public_number_definition(true);
    let foreign = definition.imports[0].signature.qualified;
    let original_pin = definition.graphs[0].data.nodes[0].pins[1];
    let embedded = EmbeddedBehavior {
        definition,
        slot: BehaviorSlot {
            targets: BTreeMap::<BindingId, u64>::new(),
            resources: BTreeMap::from([(binding, 7u64)]),
            initial_values: Default::default(),
        },
    };
    embedded.validate(Default::default()).unwrap();
    let mut ids = SequenceIdGenerator::new(99_950_000);
    let mut mapping =
        BehaviorIdentityMap::for_namespace(ids.next_raw(), &embedded.definition).unwrap();
    let copied = mapping.apply(&embedded).unwrap();
    assert_eq!(
        property(&copied.definition).context_target,
        Some(LibraryContextTarget::PublicInterface {
            import: mapping.imports[&import]
        })
    );
    assert_eq!(copied.definition.imports[0].signature.qualified, foreign);
    let receiver = &copied.definition.graphs[0].data.nodes[0].dynamic_pins[1];
    assert_eq!(receiver.id.as_ref(), LIBRARY_PUBLIC_TARGET_PIN);
    assert_eq!(receiver.port, None);
    assert_eq!(receiver.data_type, PinType::Handle);
    assert_ne!(
        copied.definition.graphs[0].data.nodes[0].pins[1],
        original_pin
    );
    assert_eq!(
        copied.slot.resources.get(&mapping.bindings[&binding]),
        Some(&7u64)
    );
    mapping.imports.remove(&import);
    assert!(mapping.apply(&embedded).is_err());
}
