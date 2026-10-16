use cell_blueprint_function::*;
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
};

fn scalar(key: &str, ty: ScalarType, default: Option<ScalarValue>) -> CallablePortSpec {
    CallablePortSpec {
        key: key.into(),
        name: key.into(),
        value_type: ty,
        default: default.map(Into::into),
        constraints: ScalarConstraints::None,
    }
}
fn identity() -> LibraryIdentity {
    LibraryIdentity {
        id: "org.example.native".into(),
        namespace: "ed19c6a7-b73a-4bf5-952f-09c1c732440d".parse().unwrap(),
        version: "1.0.0".into(),
    }
}
fn spec(id: &str) -> CallableSpec {
    CallableSpec {
        host_context: None,
        id: id.into(),
        version: "1.0.0".into(),
        name: id.into(),
        category: "math".into(),
        description: String::new(),
        effect: CallableEffect::Compute,
        call_kind: CallableKind::Function,
        determinism: CallableDeterminism::InputDeterministic,
        query_epoch: QueryEpoch::None,
        state_model: CallableStateModel::Invocation,
        inputs: vec![scalar(
            "input",
            ScalarType::Number,
            Some(ScalarValue::Number(2.0)),
        )],
        parameters: vec![],
        outputs: vec![scalar("result", ScalarType::Number, None)],
        capabilities: vec![],
        errors: vec![],
    }
}
fn register(callable: NativeCallable) -> NativeLibrary {
    NativeLibrary::new(
        identity(),
        "Native SDK test".into(),
        "".into(),
        vec![callable],
        "native-test-1".into(),
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )
    .unwrap()
}
fn double(input: f64) -> f64 {
    input * 2.0
}
fn invoke_double(inputs: &PreparedInputs) -> NodeResult<OwnedOutputs> {
    OwnedOutputs::from_return(double(inputs.get("input")?), &["result"])
}
fn args(values: impl IntoIterator<Item = (&'static str, ScalarValue)>) -> CallArguments {
    CallArguments {
        inputs: values
            .into_iter()
            .map(|(key, value)| (key.into(), value))
            .collect(),
        parameters: BTreeMap::new(),
    }
}

#[test]
fn rust_and_registered_calls_use_same_real_algorithm_and_frozen_reference() {
    let library = register(NativeCallable::new(
        spec("double"),
        NativeInvoker::Compute(invoke_double),
    ));
    let reference = library.exact_ref("double").unwrap();
    let output = library
        .invoke_exact(
            &reference,
            args([("input", ScalarValue::Number(3.5))]),
            NativeCallContext::None,
            Default::default(),
        )
        .unwrap();
    assert_eq!(output.values()["result"], ScalarValue::Number(double(3.5)));
    let default = library
        .invoke_exact(
            &reference,
            CallArguments::default(),
            NativeCallContext::None,
            Default::default(),
        )
        .unwrap();
    assert_eq!(default.values()["result"], ScalarValue::Number(4.0));
    let mut stale = reference.clone();
    stale.identity.contract_digest = format!("sha256:{}", "f".repeat(64));
    assert_eq!(
        library
            .invoke_exact(
                &stale,
                CallArguments::default(),
                NativeCallContext::None,
                Default::default()
            )
            .unwrap_err()
            .kind(),
        NodeErrorKind::IdentityMismatch
    );
    let mut stale = reference;
    if let ImplementationRef::Builtin {
        implementation_release,
        ..
    } = &mut stale.implementation
    {
        *implementation_release = "other-release".into();
    }
    assert_eq!(
        library
            .invoke_exact(
                &stale,
                CallArguments::default(),
                NativeCallContext::None,
                Default::default()
            )
            .unwrap_err()
            .kind(),
        NodeErrorKind::IdentityMismatch
    );
}

#[test]
fn complete_input_validation_rejects_wrong_groups_unknown_keys_and_invalid_values() {
    let mut declaration = spec("double");
    declaration.inputs[0].default = None;
    declaration.inputs[0].constraints = ScalarConstraints::Number {
        min: Some(0.0),
        max: Some(10.0),
    };
    let library = register(NativeCallable::new(
        declaration,
        NativeInvoker::Compute(invoke_double),
    ));
    let reference = library.exact_ref("double").unwrap();
    for invalid in [
        CallArguments::default(),
        args([("input", ScalarValue::Integer(1))]),
        args([("input", ScalarValue::Number(-1.0))]),
        args([("input", ScalarValue::Number(f64::NAN))]),
        args([("extra", ScalarValue::Number(1.0))]),
        CallArguments {
            inputs: BTreeMap::new(),
            parameters: [("input".into(), ScalarValue::Number(1.0))].into(),
        },
    ] {
        assert_eq!(
            library
                .invoke_exact(
                    &reference,
                    invalid,
                    NativeCallContext::None,
                    Default::default()
                )
                .unwrap_err()
                .kind(),
            NodeErrorKind::InvalidInput
        );
    }
}

#[test]
fn immutable_parameters_use_their_own_keys_and_validated_defaults() {
    fn invoke(inputs: &PreparedInputs) -> NodeResult<OwnedOutputs> {
        OwnedOutputs::from_return(
            inputs.get::<f64>("input")? * inputs.get::<i64>("scale")? as f64,
            &["result"],
        )
    }
    let mut declaration = spec("scaled");
    declaration.parameters.push(CallableParameterSpec {
        key: "scale".into(),
        name: "倍数".into(),
        value_type: ScalarType::Integer,
        default: Some(blueprint_definition::AuthorValue::Integer(3)),
        constraints: ScalarConstraints::Integer {
            min: Some(1),
            max: Some(8),
        },
    });
    let library = register(NativeCallable::new(
        declaration,
        NativeInvoker::Compute(invoke),
    ));
    let reference = library.exact_ref("scaled").unwrap();
    let output = library
        .invoke_exact(
            &reference,
            CallArguments::default(),
            NativeCallContext::None,
            Default::default(),
        )
        .unwrap();
    assert_eq!(output.values()["result"], ScalarValue::Number(6.0));
    let invalid = CallArguments {
        parameters: [("scale".into(), ScalarValue::Integer(9))].into(),
        ..Default::default()
    };
    assert!(
        library
            .invoke_exact(
                &reference,
                invalid,
                NativeCallContext::None,
                Default::default()
            )
            .is_err()
    );
}

#[test]
fn scalar_and_tuple_outputs_are_complete_and_failure_publishes_no_partial_values() {
    fn invoke(inputs: &PreparedInputs) -> NodeResult<OwnedOutputs> {
        let input = inputs.get::<f64>("input")?;
        OwnedOutputs::from_return(
            (input * 2.0, format!("值={input}"), true, i64::MAX),
            &["double", "text", "flag", "exact"],
        )
    }
    let mut declaration = spec("tuple");
    declaration.outputs = vec![
        scalar("double", ScalarType::Number, None),
        scalar("text", ScalarType::String, None),
        scalar("flag", ScalarType::Boolean, None),
        scalar("exact", ScalarType::Integer, None),
    ];
    let library = register(NativeCallable::new(
        declaration,
        NativeInvoker::Compute(invoke),
    ));
    let result = library
        .invoke_exact(
            &library.exact_ref("tuple").unwrap(),
            CallArguments::default(),
            NativeCallContext::None,
            Default::default(),
        )
        .unwrap();
    assert_eq!(result.values().len(), 4);
    assert_eq!(result.values()["exact"], ScalarValue::Integer(i64::MAX));
    assert_eq!(
        <(f64, String, bool, i64) as BlueprintOutputs>::TYPES,
        &[
            ScalarType::Number,
            ScalarType::String,
            ScalarType::Boolean,
            ScalarType::Integer
        ]
    );
    assert!(OwnedOutputs::from_return((1.0, f64::NAN), &["first", "second"]).is_err());
    assert!(OwnedOutputs::from_return((1.0, 2.0), &["same", "same"]).is_err());
    assert!(OwnedOutputs::from_return(1.0, &[]).is_err());
}

#[test]
fn output_key_set_type_constraints_and_budget_are_all_checked() {
    fn wrong_key(_: &PreparedInputs) -> NodeResult<OwnedOutputs> {
        OwnedOutputs::from_return(4.0, &["unregistered"])
    }
    fn wrong_type(_: &PreparedInputs) -> NodeResult<OwnedOutputs> {
        OwnedOutputs::from_return("text".to_string(), &["result"])
    }
    for invoke in [
        wrong_key as fn(&PreparedInputs) -> NodeResult<OwnedOutputs>,
        wrong_type,
    ] {
        let library = register(NativeCallable::new(
            spec("broken"),
            NativeInvoker::Compute(invoke),
        ));
        assert_eq!(
            library
                .invoke_exact(
                    &library.exact_ref("broken").unwrap(),
                    CallArguments::default(),
                    NativeCallContext::None,
                    Default::default()
                )
                .unwrap_err()
                .kind(),
            NodeErrorKind::InvalidOutput
        );
    }
    let mut declaration = spec("bounded");
    declaration.outputs[0].constraints = ScalarConstraints::Number {
        min: None,
        max: Some(3.0),
    };
    let library = register(NativeCallable::new(
        declaration,
        NativeInvoker::Compute(invoke_double),
    ));
    assert_eq!(
        library
            .invoke_exact(
                &library.exact_ref("bounded").unwrap(),
                CallArguments::default(),
                NativeCallContext::None,
                Default::default()
            )
            .unwrap_err()
            .kind(),
        NodeErrorKind::InvalidOutput
    );
    let library = register(NativeCallable::new(
        spec("double"),
        NativeInvoker::Compute(invoke_double),
    ));
    let limits = InvocationLimits {
        total_bytes: 13,
        ..Default::default()
    };
    assert_eq!(
        library
            .invoke_exact(
                &library.exact_ref("double").unwrap(),
                CallArguments::default(),
                NativeCallContext::None,
                limits
            )
            .unwrap_err()
            .kind(),
        NodeErrorKind::BudgetExceeded
    );
}

struct BoundHost {
    value: ScalarValue,
    epoch: Cell<u64>,
    writes: usize,
    change_during_read: bool,
}
impl BoundScalarQuery for BoundHost {
    fn get_bound_value(&self) -> NodeResult<ScalarValue> {
        if self.change_during_read {
            self.epoch.set(self.epoch.get() + 1);
        }
        Ok(self.value.clone())
    }
    fn state_epoch(&self) -> u64 {
        self.epoch.get()
    }
}
impl BoundScalarEffect for BoundHost {
    fn set_bound_value(&mut self, value: ScalarValue) -> NodeResult<()> {
        self.value = value;
        self.epoch.set(self.epoch.get() + 1);
        self.writes += 1;
        Ok(())
    }
}
fn host() -> BoundHost {
    BoundHost {
        value: ScalarValue::Number(7.0),
        epoch: Cell::new(1),
        writes: 0,
        change_during_read: false,
    }
}
fn query(_: &PreparedInputs, ctx: &QueryContext<'_>) -> NodeResult<OwnedOutputs> {
    OwnedOutputs::from_return(f64::from_value(&ctx.get_bound_value()?)?, &["result"])
}
fn effect(inputs: &PreparedInputs, ctx: &mut EffectContext<'_>) -> NodeResult<OwnedOutputs> {
    ctx.set_bound_value(inputs.get::<f64>("input")?.into_value()?)?;
    OwnedOutputs::from_return((), &[])
}
fn host_spec(write: bool) -> CallableSpec {
    let mut spec = spec(if write { "set_bound" } else { "read_bound" });
    spec.effect = if write {
        CallableEffect::Write
    } else {
        CallableEffect::Query
    };
    spec.determinism = CallableDeterminism::Unspecified;
    spec.query_epoch = if write {
        QueryEpoch::None
    } else {
        QueryEpoch::HostEpoch
    };
    spec.capabilities = vec![if write {
        "cell.bound_scalar.write".into()
    } else {
        "cell.bound_scalar.read".into()
    }];
    if write {
        spec.outputs.clear()
    } else {
        spec.inputs.clear()
    }
    spec
}

#[test]
fn query_reads_a_real_bound_host_and_observes_epoch_changes() {
    let library = register(NativeCallable::new(
        host_spec(false),
        NativeInvoker::Query(query),
    ));
    let reference = library.exact_ref("read_bound").unwrap();
    let mut host = host();
    let grants: BTreeSet<_> = ["cell.bound_scalar.read".into()].into();
    for expected in [7.0, 9.0] {
        host.value = ScalarValue::Number(expected);
        host.epoch.set(host.epoch.get() + 1);
        let result = library
            .invoke_exact(
                &reference,
                CallArguments::default(),
                NativeCallContext::Query {
                    host: &host,
                    capabilities: &grants,
                },
                Default::default(),
            )
            .unwrap();
        assert_eq!(result.values()["result"], ScalarValue::Number(expected));
    }
    host.change_during_read = true;
    assert_eq!(
        library
            .invoke_exact(
                &reference,
                CallArguments::default(),
                NativeCallContext::Query {
                    host: &host,
                    capabilities: &grants
                },
                Default::default()
            )
            .unwrap_err()
            .kind(),
        NodeErrorKind::ContextUnavailable
    );
}

#[test]
fn effects_require_actual_grants_and_each_operation_must_be_declared() {
    let library = register(NativeCallable::new(
        host_spec(true),
        NativeInvoker::Effect(effect),
    ));
    let reference = library.exact_ref("set_bound").unwrap();
    let mut host = host();
    let no_grants = BTreeSet::new();
    assert_eq!(
        library
            .invoke_exact(
                &reference,
                CallArguments::default(),
                NativeCallContext::Effect {
                    host: &mut host,
                    capabilities: &no_grants
                },
                Default::default()
            )
            .unwrap_err()
            .kind(),
        NodeErrorKind::PermissionDenied
    );
    assert_eq!(host.writes, 0);
    let grants: BTreeSet<_> = ["cell.bound_scalar.write".into()].into();
    let result = library
        .invoke_exact(
            &reference,
            args([("input", ScalarValue::Number(12.0))]),
            NativeCallContext::Effect {
                host: &mut host,
                capabilities: &grants,
            },
            Default::default(),
        )
        .unwrap();
    assert!(result.values().is_empty());
    assert_eq!(host.writes, 1);
    assert_eq!(host.value, ScalarValue::Number(12.0));
    let mut misdeclared = host_spec(true);
    misdeclared.capabilities = vec!["cell.bound_scalar.read".into()];
    let library = register(NativeCallable::new(
        misdeclared,
        NativeInvoker::Effect(effect),
    ));
    let read_grant: BTreeSet<_> = ["cell.bound_scalar.read".into()].into();
    assert_eq!(
        library
            .invoke_exact(
                &library.exact_ref("set_bound").unwrap(),
                CallArguments::default(),
                NativeCallContext::Effect {
                    host: &mut host,
                    capabilities: &read_grant
                },
                Default::default()
            )
            .unwrap_err()
            .kind(),
        NodeErrorKind::PermissionDenied
    );
    assert_eq!(host.writes, 1);
}

#[test]
fn host_transfer_and_call_quotas_are_shared_and_checked_before_effects() {
    fn large_write(_: &PreparedInputs, ctx: &mut EffectContext<'_>) -> NodeResult<OwnedOutputs> {
        ctx.set_bound_value(ScalarValue::String("x".repeat(40)))?;
        OwnedOutputs::from_return((), &[])
    }
    let grants: BTreeSet<_> = ["cell.bound_scalar.write".into()].into();
    let library = register(NativeCallable::new(
        host_spec(true),
        NativeInvoker::Effect(large_write),
    ));
    let mut target = host();
    let limits = InvocationLimits {
        scalar_bytes: 64,
        total_bytes: 32,
        ..Default::default()
    };
    let error = library
        .invoke_exact(
            &library.exact_ref("set_bound").unwrap(),
            CallArguments::default(),
            NativeCallContext::Effect {
                host: &mut target,
                capabilities: &grants,
            },
            limits,
        )
        .unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::BudgetExceeded);
    assert_eq!(target.writes, 0);

    let library = register(NativeCallable::new(
        host_spec(true),
        NativeInvoker::Effect(effect),
    ));
    let limits = InvocationLimits {
        host_calls: 0,
        ..Default::default()
    };
    assert_eq!(
        library
            .invoke_exact(
                &library.exact_ref("set_bound").unwrap(),
                CallArguments::default(),
                NativeCallContext::Effect {
                    host: &mut target,
                    capabilities: &grants
                },
                limits
            )
            .unwrap_err()
            .kind(),
        NodeErrorKind::BudgetExceeded
    );
    assert_eq!(target.writes, 0);

    fn twice(inputs: &PreparedInputs, ctx: &mut EffectContext<'_>) -> NodeResult<OwnedOutputs> {
        let value = inputs.get::<f64>("input")?;
        ctx.set_bound_value(value.into_value()?)?;
        ctx.set_bound_value((value + 1.0).into_value()?)?;
        OwnedOutputs::from_return((), &[])
    }
    let library = register(NativeCallable::new(
        host_spec(true),
        NativeInvoker::Effect(twice),
    ));
    let limits = InvocationLimits {
        host_calls: 1,
        ..Default::default()
    };
    assert_eq!(
        library
            .invoke_exact(
                &library.exact_ref("set_bound").unwrap(),
                CallArguments::default(),
                NativeCallContext::Effect {
                    host: &mut target,
                    capabilities: &grants
                },
                limits
            )
            .unwrap_err()
            .kind(),
        NodeErrorKind::BudgetExceeded
    );
    assert_eq!(target.writes, 1);
    assert_eq!(target.value, ScalarValue::Number(2.0));
}

#[test]
fn query_host_transfer_and_return_share_the_same_total_byte_budget() {
    let library = register(NativeCallable::new(
        host_spec(false),
        NativeInvoker::Query(query),
    ));
    let grants: BTreeSet<_> = ["cell.bound_scalar.read".into()].into();
    let target = host();
    // One Host f64 consumes 8 bytes; final f64 + its key consumes another 14.
    let limits = InvocationLimits {
        total_bytes: 20,
        ..Default::default()
    };
    assert_eq!(
        library
            .invoke_exact(
                &library.exact_ref("read_bound").unwrap(),
                CallArguments::default(),
                NativeCallContext::Query {
                    host: &target,
                    capabilities: &grants
                },
                limits
            )
            .unwrap_err()
            .kind(),
        NodeErrorKind::BudgetExceeded
    );
}

#[test]
fn declared_business_errors_preserve_code_and_field_without_default_success() {
    fn fail(_: &PreparedInputs) -> NodeResult<OwnedOutputs> {
        OwnedOutputs::from_return(
            Err::<f64, _>(
                NodeError::business("org.example.native.expected", "拒绝输入").with_field("input"),
            ),
            &["result"],
        )
    }
    fn spoof(_: &PreparedInputs) -> NodeResult<OwnedOutputs> {
        Err(NodeError::business("cell.permission.denied", "forged"))
    }
    let mut declaration = spec("failure");
    declaration.errors.push(CallableErrorSpec {
        code: "org.example.native.expected".into(),
        name: "expected".into(),
        description: String::new(),
        retryable: false,
    });
    let library = register(NativeCallable::new(
        declaration.clone(),
        NativeInvoker::Compute(fail),
    ));
    let error = library
        .invoke_exact(
            &library.exact_ref("failure").unwrap(),
            CallArguments::default(),
            NativeCallContext::None,
            Default::default(),
        )
        .unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::Business);
    assert_eq!(error.code(), "org.example.native.expected");
    assert_eq!(error.field(), Some("input"));
    let library = register(NativeCallable::new(
        declaration,
        NativeInvoker::Compute(spoof),
    ));
    assert_eq!(
        library
            .invoke_exact(
                &library.exact_ref("failure").unwrap(),
                CallArguments::default(),
                NativeCallContext::None,
                Default::default()
            )
            .unwrap_err()
            .kind(),
        NodeErrorKind::UndeclaredError
    );
}

#[test]
fn registration_checks_invoker_contract_and_sync_entry_refuses_task() {
    let callable = NativeCallable::new(host_spec(false), NativeInvoker::Compute(invoke_double));
    assert!(
        NativeLibrary::new(
            identity(),
            "bad".into(),
            "".into(),
            vec![callable],
            "release".into(),
            vec![LibraryTarget::Native]
        )
        .is_err()
    );
    let mut task = spec("task");
    task.call_kind = CallableKind::Task;
    let library = register(NativeCallable::new(
        task,
        NativeInvoker::Compute(invoke_double),
    ));
    assert_eq!(
        library
            .invoke_exact(
                &library.exact_ref("task").unwrap(),
                CallArguments::default(),
                NativeCallContext::None,
                Default::default()
            )
            .unwrap_err()
            .kind(),
        NodeErrorKind::UnsupportedCall
    );
}

#[test]
fn scalar_aliases_and_negative_zero_follow_the_same_native_boundary() {
    type Number = f64;
    assert_eq!(Number::TYPE, ScalarType::Number);
    let ScalarValue::Number(zero) = (-0.0f64).into_value().unwrap() else {
        panic!()
    };
    assert_eq!(zero.to_bits(), 0.0f64.to_bits());
    assert_eq!(
        f64::from_value(&ScalarValue::Number(-0.0))
            .unwrap()
            .to_bits(),
        0.0f64.to_bits()
    );
    assert!(f64::NAN.into_value().is_err());
    assert!(i64::from_value(&ScalarValue::Number(1.0)).is_err());
}

#[test]
fn current_scalar_sdk_native_guest_and_wire_refuse_bytes_even_without_scalar_values() {
    let mut declaration = spec("bytes");
    declaration.call_kind = CallableKind::Task;
    declaration.inputs[0].value_type = ScalarType::Bytes;
    declaration.inputs[0].default = None;
    declaration.outputs[0].value_type = ScalarType::Bytes;
    let callable = NativeCallable::new(declaration.clone(), NativeInvoker::Compute(invoke_double));
    let error = match NativeLibrary::new(
        identity(),
        "Bytes".into(),
        "".into(),
        vec![callable.clone()],
        "bytes-test-1".into(),
        vec![LibraryTarget::Native],
    ) {
        Ok(_) => panic!("scalar native library accepted a bytes descriptor"),
        Err(error) => error,
    };
    assert_eq!(error.kind(), NodeErrorKind::InvalidContract);
    assert!(error.message().contains("buffer context"));
    let error =
        match guest::GuestLibrary::new(identity(), "Bytes".into(), "".into(), vec![callable]) {
            Ok(_) => panic!("scalar guest library accepted a bytes descriptor"),
            Err(error) => error,
        };
    assert_eq!(error.kind(), NodeErrorKind::InvalidContract);
    assert!(error.message().contains("buffer context"));
    assert_eq!(
        wire::encode_request(&declaration, &CallArguments::default(), Default::default())
            .unwrap_err()
            .kind(),
        NodeErrorKind::InvalidContract
    );
    assert_eq!(
        wire::encode_response(
            &declaration,
            Ok(OwnedOutputs::default()),
            Default::default()
        )
        .unwrap_err()
        .kind(),
        NodeErrorKind::InvalidContract
    );
}

#[test]
fn scalar_static_field_explicitly_refuses_bytes_before_emission() {
    let field = guest::StaticField {
        key: "bytes",
        name: "Bytes",
        value_type: ScalarType::Bytes,
        default: None,
        constraints: guest::StaticConstraints::None,
    };
    let refused = std::panic::catch_unwind(|| field.checked());
    assert!(refused.is_err());
}
