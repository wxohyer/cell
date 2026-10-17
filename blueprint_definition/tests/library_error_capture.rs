use blueprint_definition::{function_library::*, *};
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SequenceIdGenerator};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

fn fixture() -> BlueprintDefinition {
    let mut ids = SequenceIdGenerator::new(6_100_000);
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    let spec = &mut library.functions[0];
    spec.call_kind = CallableKind::Task;
    spec.errors.push(CallableErrorSpec {
        code: "org.example.math.range".into(),
        name: "Range".into(),
        description: "Declared business range error".into(),
        retryable: false,
    });
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: "lerp".into(),
            contract_version: "1.0.0".into(),
            contract_digest: format!("sha256:{}", "a".repeat(64)),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "uninstalled-contract-test".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    let mut def = BlueprintDefinition::new(ids.generate());
    let import = ids.generate();
    def.library_imports.push(LibraryImport {
        reference_owner: None,
        id: import,
        library,
        callables: vec![reference],
        package_source: None,
    });
    let mut node = NodeData::new(ids.generate(), NodeTemplate::LibraryCall);
    node.property = NodeProperty::LibraryCall(LibraryCallProperty {
        import: Some(import),
        function_id: "lerp".into(),
        ..Default::default()
    });
    def.graphs.push(GraphDefinition {
        id: ids.generate(),
        name: "Main".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    def.graphs[0].data.push_node(node, [0., 0.]);
    refresh(&mut def);
    def
}
fn call_mut(def: &mut BlueprintDefinition) -> &mut LibraryCallProperty {
    let NodeProperty::LibraryCall(call) = &mut def.graphs[0].data.nodes[0].property else {
        panic!()
    };
    call
}
fn refresh(def: &mut BlueprintDefinition) {
    let mut node = def.graphs[0].data.nodes[0].clone();
    node.dynamic_pins = node_signature(def, def.graphs[0].id, &node, &[]).unwrap();
    node.pins = node
        .dynamic_pins
        .iter()
        .map(|pin| NamespacedIdGenerator::new(*node.id.as_raw()).derive(format!("pin/{}", pin.id)))
        .collect();
    def.graphs[0].data.nodes[0] = node;
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn default_mode_omits_field_and_preserves_ordinary_call_codec() {
    let old = r#"{"import":null,"function_id":"","input_overrides":{},"parameter_overrides":{}}"#;
    let call: LibraryCallProperty = serde_json::from_str(old).unwrap();
    assert_eq!(call.error_mode, LibraryErrorMode::Propagate);
    assert!(call.error_mode.is_propagate());
    assert_eq!(serde_json::to_string(&call).unwrap(), old);
    let explicit = old.replace(
        "\"function_id\":\"\"",
        "\"function_id\":\"\",\"error_mode\":\"propagate\"",
    );
    assert_eq!(
        serde_json::from_str::<LibraryCallProperty>(&explicit).unwrap(),
        call
    );
    let mut capture = call;
    capture.error_mode = LibraryErrorMode::CaptureBusiness;
    let encoded = serde_json::to_string(&capture).unwrap();
    assert!(encoded.contains(r#""error_mode":"capture_business""#));
    assert_eq!(
        serde_json::from_str::<LibraryCallProperty>(&encoded).unwrap(),
        capture
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn mode_codec_rejects_unknown_values_shapes_duplicates_and_fields() {
    for raw in [
        "null",
        "{}",
        "[]",
        "true",
        "1",
        r#""Propagate""#,
        r#""capture""#,
        r#""capture_business ""#,
    ] {
        assert!(
            serde_json::from_str::<LibraryErrorMode>(raw).is_err(),
            "{raw}"
        );
        let raw = format!(r#"{{"import":null,"function_id":"","error_mode":{raw}}}"#);
        assert!(
            serde_json::from_str::<LibraryCallProperty>(&raw).is_err(),
            "{raw}"
        );
    }
    for raw in [
        r#"{"import":null,"function_id":"","error_mode":"propagate","error_mode":"capture_business"}"#,
        r#"{"import":null,"function_id":"","errorMode":"capture_business"}"#,
        r#"[null,"","capture_business",{},{}]"#,
    ] {
        assert!(
            serde_json::from_str::<LibraryCallProperty>(raw).is_err(),
            "{raw}"
        );
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn unselected_capture_rejected_locally_by_signature_and_whole_definition() {
    let mut def = fixture();
    let node = &mut def.graphs[0].data.nodes[0];
    node.property = NodeProperty::LibraryCall(LibraryCallProperty {
        error_mode: LibraryErrorMode::CaptureBusiness,
        ..Default::default()
    });
    node.dynamic_pins.clear();
    node.pins.clear();
    assert!(node.validate().is_err());
    assert!(node_signature(&def, def.graphs[0].id, &def.graphs[0].data.nodes[0], &[]).is_err());
    assert!(def.validate(Default::default()).is_err());
    call_mut(&mut def).error_mode = LibraryErrorMode::Propagate;
    refresh(&mut def);
    def.validate(Default::default()).unwrap();
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn only_declared_error_compute_tasks_admit_capture() {
    for (effect, kind, declared_errors) in [
        (CallableEffect::Compute, CallableKind::Function, true),
        (CallableEffect::Query, CallableKind::Task, true),
        (CallableEffect::Write, CallableKind::Task, true),
        (CallableEffect::Compute, CallableKind::Task, false),
    ] {
        let mut def = fixture();
        let spec = &mut def.library_imports[0].library.functions[0];
        spec.effect = effect;
        spec.call_kind = kind;
        if !declared_errors {
            spec.errors.clear();
        }
        call_mut(&mut def).error_mode = LibraryErrorMode::CaptureBusiness;
        assert!(node_signature(&def, def.graphs[0].id, &def.graphs[0].data.nodes[0], &[]).is_err());
        assert!(def.validate(Default::default()).is_err());
    }
    let mut def = fixture();
    call_mut(&mut def).error_mode = LibraryErrorMode::CaptureBusiness;
    refresh(&mut def);
    def.validate(Default::default()).unwrap();
    // Ordinary Function/no-error contracts remain legal when propagating.
    def.library_imports[0].library.functions[0].call_kind = CallableKind::Function;
    def.library_imports[0].library.functions[0].errors.clear();
    call_mut(&mut def).error_mode = LibraryErrorMode::Propagate;
    refresh(&mut def);
    def.validate(Default::default()).unwrap();
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn capture_signature_preserves_completed_success_ports_and_authored_pin_ids() {
    let mut def = fixture();
    let old = def.graphs[0].data.nodes[0].clone();
    call_mut(&mut def).error_mode = LibraryErrorMode::CaptureBusiness;
    refresh(&mut def);
    let node = &def.graphs[0].data.nodes[0];
    assert_eq!(
        &node.dynamic_pins[..old.dynamic_pins.len()],
        &old.dynamic_pins
    );
    assert_eq!(&node.pins[..old.pins.len()], &old.pins);
    assert_eq!(node.dynamic_pins.len(), old.dynamic_pins.len() + 4);
    assert!(
        node.dynamic_pins
            .iter()
            .any(|pin| pin.id == "completed" && pin.data_type == PinType::Flow)
    );
    let failed = node
        .dynamic_pins
        .iter()
        .find(|pin| pin.id == "failed")
        .unwrap();
    assert_eq!(
        (failed.data_type, failed.direction, failed.port),
        (PinType::Flow, PinDirection::Output, None)
    );
    for key in ["code", "message", "field"] {
        let id = library_error_port_id(key).unwrap();
        let pin = node
            .dynamic_pins
            .iter()
            .find(|pin| pin.port == Some(id))
            .unwrap();
        assert_eq!(pin.id, id.to_string());
        assert_eq!(
            (pin.data_type, pin.direction),
            (PinType::String, PinDirection::Output)
        );
    }
    def.validate(Default::default()).unwrap();
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn reserved_error_identity_is_golden_and_accepts_only_three_exact_keys() {
    for (key, id) in [
        ("code", "bpport:ab0f58b1-20bb-537b-81cb-d6458685c310"),
        ("message", "bpport:608daa73-fc36-5df9-997c-570c21c69b88"),
        ("field", "bpport:39b1adb9-371e-51b1-9f58-7143b2f61854"),
    ] {
        assert_eq!(library_error_port_id(key).unwrap().to_string(), id);
    }
    for key in [
        "",
        "error",
        "Code",
        "code ",
        "error_code",
        "completed",
        "failed",
    ] {
        assert!(library_error_port_id(key).is_err(), "{key}");
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn actual_success_keys_named_like_errors_use_separate_identities_and_unchanged_contract() {
    let mut def = fixture();
    let spec = &mut def.library_imports[0].library.functions[0];
    for key in ["code", "message", "field"] {
        let mut output = spec.outputs[0].clone();
        output.key = key.into();
        output.name = key.into();
        spec.outputs.push(output);
    }
    let contract = serde_json::to_vec(&def.library_imports[0].library).unwrap();
    let reference = def.library_imports[0].callables.clone();
    call_mut(&mut def).error_mode = LibraryErrorMode::CaptureBusiness;
    refresh(&mut def);
    let import = &def.library_imports[0];
    for key in ["code", "message", "field"] {
        let success = derive_port_id(
            import.library.namespace,
            "lerp",
            CallablePortRole::Output,
            key,
        )
        .unwrap();
        assert_ne!(success, library_error_port_id(key).unwrap());
        assert!(
            def.graphs[0].data.nodes[0]
                .dynamic_pins
                .iter()
                .any(|pin| pin.port == Some(success))
        );
    }
    assert_eq!(serde_json::to_vec(&import.library).unwrap(), contract);
    assert_eq!(import.callables, reference);
    def.validate(Default::default()).unwrap();
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn capture_roundtrip_and_whole_definition_copy_keep_host_ports_and_exact_contract() {
    let mut def = fixture();
    call_mut(&mut def).error_mode = LibraryErrorMode::CaptureBusiness;
    refresh(&mut def);
    let raw = serde_json::to_vec(&def).unwrap();
    let decoded: BlueprintDefinition = serde_json::from_slice(&raw).unwrap();
    decoded.validate(Default::default()).unwrap();
    assert_eq!(decoded, def);
    let embedded: EmbeddedBehavior<(), ()> = EmbeddedBehavior {
        definition: def.clone(),
        slot: Default::default(),
    };
    let map = BehaviorIdentityMap::for_namespace(
        "4b125a68-10d2-4b0e-942c-ddcc62f9a0c9".parse().unwrap(),
        &def,
    )
    .unwrap();
    let copied = map.apply(&embedded).unwrap();
    copied.definition.validate(Default::default()).unwrap();
    assert_ne!(copied.definition.id, def.id);
    assert_eq!(
        copied.definition.library_imports[0].library,
        def.library_imports[0].library
    );
    assert_eq!(
        copied.definition.library_imports[0].callables,
        def.library_imports[0].callables
    );
    assert_eq!(
        copied.definition.graphs[0].data.nodes[0].dynamic_pins,
        def.graphs[0].data.nodes[0].dynamic_pins
    );
    let NodeProperty::LibraryCall(call) = &copied.definition.graphs[0].data.nodes[0].property
    else {
        panic!()
    };
    assert_eq!(call.error_mode, LibraryErrorMode::CaptureBusiness);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn maximum_capture_signature_allows_only_four_extra_pins_and_keeps_total_budget() {
    let mut def = fixture();
    let spec = &mut def.library_imports[0].library.functions[0];
    let input = spec.inputs[0].clone();
    let output = spec.outputs[0].clone();
    spec.inputs = (0..256)
        .map(|i| {
            let mut f = input.clone();
            f.key = format!("i{i}");
            f
        })
        .collect();
    spec.outputs = (0..256)
        .map(|i| {
            let mut f = output.clone();
            f.key = format!("o{i}");
            f
        })
        .collect();
    refresh(&mut def);
    assert_eq!(def.graphs[0].data.nodes[0].dynamic_pins.len(), 514);
    def.validate(Default::default()).unwrap();
    call_mut(&mut def).error_mode = LibraryErrorMode::CaptureBusiness;
    refresh(&mut def);
    assert_eq!(def.graphs[0].data.nodes[0].dynamic_pins.len(), 518);
    def.validate(Default::default()).unwrap();
    assert!(
        def.validate(DefinitionLimits {
            ports: 517,
            ..Default::default()
        })
        .is_err()
    );
    let mut ordinary = def.graphs[0].data.nodes[0].clone();
    let NodeProperty::LibraryCall(call) = &mut ordinary.property else {
        panic!()
    };
    call.error_mode = LibraryErrorMode::Propagate;
    assert!(
        ordinary.validate().is_err(),
        "propagate keeps the 514-pin bound"
    );
    let mut too_many = def.graphs[0].data.nodes[0].clone();
    let mut extra = too_many.dynamic_pins[0].clone();
    extra.id = "extra".into();
    too_many.dynamic_pins.push(extra);
    too_many
        .pins
        .push(NamespacedIdGenerator::new(*too_many.id.as_raw()).derive("extra"));
    assert!(too_many.validate().is_err());
}

fn sync_errors_fixture() -> BlueprintDefinition {
    let mut def = fixture();
    let import = &mut def.library_imports[0];
    import.library.functions[0].call_kind = CallableKind::Function;
    import.library.functions[0].inputs.truncate(1);
    import.callables[0].implementation = ImplementationRef::Wasm {
        package_digest: format!("sha256:{}", "b".repeat(64)),
        module_digest: format!("sha256:{}", "c".repeat(64)),
        abi_version: 1,
        profile: SYNC_NUMBER_ERRORS_WASM_PROFILE.into(),
        entry_key: 0,
    };
    refresh(&mut def);
    def
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn explicit_sync_error_function_capture_preserves_data_identity_and_roundtrips() {
    let mut def = sync_errors_fixture();
    def.validate(Default::default()).unwrap();
    let old = def.graphs[0].data.nodes[0].clone();
    assert!(
        old.dynamic_pins
            .iter()
            .all(|pin| pin.data_type == PinType::Number)
    );
    call_mut(&mut def).error_mode = LibraryErrorMode::CaptureBusiness;
    refresh(&mut def);
    def.validate(Default::default()).unwrap();
    let node = &def.graphs[0].data.nodes[0];
    let flows: Vec<_> = node
        .dynamic_pins
        .iter()
        .filter(|pin| pin.data_type == PinType::Flow)
        .map(|pin| pin.id.as_ref())
        .collect();
    assert_eq!(flows, ["exec", "then", "failed"]);
    for (pin, id) in old.dynamic_pins.iter().zip(&old.pins) {
        let offset = node
            .dynamic_pins
            .iter()
            .position(|candidate| candidate.id == pin.id)
            .unwrap();
        assert_eq!(&node.dynamic_pins[offset], pin);
        assert_eq!(&node.pins[offset], id);
    }
    for key in ["code", "message", "field"] {
        let id = library_error_port_id(key).unwrap();
        assert!(
            node.dynamic_pins
                .iter()
                .any(|pin| pin.port == Some(id) && pin.data_type == PinType::String)
        );
    }
    assert_eq!(
        node_semantics(&def, node).unwrap(),
        NodeSemantics {
            has_external_effect: false,
            may_suspend: false
        }
    );
    let reopened: BlueprintDefinition =
        serde_json::from_slice(&serde_json::to_vec(&def).unwrap()).unwrap();
    reopened.validate(Default::default()).unwrap();
    assert_eq!(def, reopened);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn sync_error_profile_does_not_widen_old_profile_or_native_function_capture() {
    let mut def = sync_errors_fixture();
    let import = &def.library_imports[0];
    let spec = &import.library.functions[0];
    assert!(library_call_can_capture_business_errors(
        spec,
        &import.callables[0]
    ));
    assert!(
        validate_wasm_callable_in_library(&import.library, spec, SYNC_NUMBER_ERRORS_WASM_PROFILE)
            .is_ok()
    );
    assert!(
        validate_wasm_callable_in_library(&import.library, spec, SYNC_NUMBER_WASM_PROFILE).is_err()
    );
    for profile in [SCALAR_WASM_PROFILE, BUFFER_WASM_PROFILE, TYPED_WASM_PROFILE] {
        assert!(validate_wasm_callable_in_library(&import.library, spec, profile).is_err());
    }
    def.library_imports[0].library.functions[0].errors.clear();
    let import = &def.library_imports[0];
    assert!(!library_call_can_capture_business_errors(
        &import.library.functions[0],
        &import.callables[0]
    ));
    assert!(
        validate_wasm_callable_in_library(
            &import.library,
            &import.library.functions[0],
            SYNC_NUMBER_ERRORS_WASM_PROFILE
        )
        .is_err()
    );
    assert!(
        validate_wasm_callable_in_library(
            &import.library,
            &import.library.functions[0],
            SYNC_NUMBER_WASM_PROFILE
        )
        .is_ok()
    );
    let def = fixture();
    let mut spec = def.library_imports[0].library.functions[0].clone();
    spec.call_kind = CallableKind::Function;
    assert!(!library_call_can_capture_business_errors(
        &spec,
        &def.library_imports[0].callables[0]
    ));
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn sync_error_diagnostic_is_bounded_by_complete_utf8_bytes_without_truncation() {
    let mut def = sync_errors_fixture();
    let code_bytes = def.library_imports[0].library.functions[0].errors[0]
        .code
        .len();
    let available = 4096 - code_bytes;
    let description = "é".repeat(available / 2) + &"x".repeat(available % 2);
    assert_eq!(code_bytes + description.len(), 4096);
    def.library_imports[0].library.functions[0].errors[0].description = description;
    def.validate(Default::default()).unwrap();
    def.library_imports[0].library.functions[0].errors[0]
        .description
        .push('x');
    assert!(def.validate(Default::default()).is_err());
    def.library_imports[0].library.functions[0].errors[0].description = "é".repeat(2049);
    assert!(def.validate(Default::default()).is_err());
}
