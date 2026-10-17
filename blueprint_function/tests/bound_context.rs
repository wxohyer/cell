//! Real native SDK invokers: errors caught by trusted Rust cannot revive a call.
use cell_blueprint_function::*;
use std::{cell::Cell, collections::BTreeSet};
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
fn spec(write: bool, bound: bool) -> CallableSpec {
    CallableSpec {
        host_context: bound.then_some(HostContextSpec::BoundObject {
            object_kind: HostContextObjectKind::UiWidget,
        }),
        id: if write { "write" } else { "read" }.into(),
        version: "1.0.0".into(),
        name: "Bound test".into(),
        category: "test".into(),
        description: String::new(),
        effect: if write {
            CallableEffect::Write
        } else {
            CallableEffect::Query
        },
        call_kind: CallableKind::Function,
        determinism: CallableDeterminism::Unspecified,
        query_epoch: if write {
            QueryEpoch::None
        } else {
            QueryEpoch::HostEpoch
        },
        state_model: CallableStateModel::Invocation,
        inputs: vec![],
        parameters: vec![],
        outputs: if write {
            vec![]
        } else {
            vec![CallablePortSpec {
                key: "result".into(),
                name: "Result".into(),
                value_type: ScalarType::Number,
                default: None,
                constraints: ScalarConstraints::None,
            }]
        },
        capabilities: vec![
            if write {
                "ui.set_value"
            } else {
                "ui.get_value"
            }
            .into(),
        ],
        errors: vec![],
    }
}
fn lib(spec: CallableSpec, invoker: NativeInvoker) -> NativeLibrary {
    NativeLibrary::new(
        LibraryIdentity {
            id: "org.example.bound".into(),
            namespace: "bff7cbda-710b-4fbf-9747-50491377b323".parse().unwrap(),
            version: "1.0.0".into(),
        },
        "Bound".into(),
        "".into(),
        vec![NativeCallable::new(spec, invoker)],
        "bound-1".into(),
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )
    .unwrap()
}
fn grants() -> BTreeSet<String> {
    ["ui.get_value", "ui.set_value", "ui.other"]
        .into_iter()
        .map(str::to_owned)
        .collect()
}
struct Host {
    value: ScalarValue,
    reads: Cell<usize>,
    writes: usize,
    error: Option<NodeError>,
    read_cap: &'static str,
    epoch_reads: Cell<usize>,
    change_epoch: bool,
}
impl Default for Host {
    fn default() -> Self {
        Self {
            value: ScalarValue::Number(0.5),
            reads: Cell::new(0),
            writes: 0,
            error: None,
            read_cap: "ui.get_value",
            epoch_reads: Cell::new(0),
            change_epoch: false,
        }
    }
}
impl BoundScalarQuery for Host {
    fn get_bound_value(&self) -> NodeResult<ScalarValue> {
        self.reads.set(self.reads.get() + 1);
        if let Some(e) = &self.error {
            Err(e.clone())
        } else {
            Ok(self.value.clone())
        }
    }
    fn state_epoch(&self) -> u64 {
        let n = self.epoch_reads.get();
        self.epoch_reads.set(n + 1);
        if self.change_epoch && n > 0 { 2 } else { 1 }
    }
    fn read_capability(&self) -> &str {
        self.read_cap
    }
}
impl BoundScalarEffect for Host {
    fn set_bound_value(&mut self, value: ScalarValue) -> NodeResult<()> {
        self.writes += 1;
        self.value = value;
        self.error.clone().map_or(Ok(()), Err)
    }
    fn write_capability(&self) -> &str {
        "ui.set_value"
    }
}
fn ignored_get(_: &PreparedInputs, c: &QueryContext<'_>) -> NodeResult<OwnedOutputs> {
    let first = c.get_bound_value();
    if first.is_err() {
        assert_eq!(first, c.get_bound_value());
    }
    OwnedOutputs::from_return(0.0, &["result"])
}
fn denied_then_write(_: &PreparedInputs, c: &mut EffectContext<'_>) -> NodeResult<OwnedOutputs> {
    let _ = c.get_bound_value();
    let _ = c.set_bound_value(ScalarValue::Number(0.9));
    OwnedOutputs::from_return((), &[])
}
fn three_writes(_: &PreparedInputs, c: &mut EffectContext<'_>) -> NodeResult<OwnedOutputs> {
    c.set_bound_value(ScalarValue::Number(0.1))?;
    let _ = c.set_bound_value(ScalarValue::Number(0.2));
    let _ = c.set_bound_value(ScalarValue::Number(0.3));
    OwnedOutputs::from_return((), &[])
}
fn invalid_write(_: &PreparedInputs, c: &mut EffectContext<'_>) -> NodeResult<OwnedOutputs> {
    let _ = c.set_bound_value(ScalarValue::Number(f64::NAN));
    let _ = c.set_bound_value(ScalarValue::Number(0.5));
    OwnedOutputs::from_return((), &[])
}
fn get_then_write(_: &PreparedInputs, c: &mut EffectContext<'_>) -> NodeResult<OwnedOutputs> {
    let _ = c.get_bound_value();
    let _ = c.set_bound_value(ScalarValue::Number(0.9));
    OwnedOutputs::from_return((), &[])
}
fn read(c: &NativeLibrary, h: &Host, l: InvocationLimits) -> NodeResult<OwnedOutputs> {
    c.invoke_exact(
        &c.exact_ref("read").unwrap(),
        Default::default(),
        NativeCallContext::Query {
            host: h,
            capabilities: &grants(),
        },
        l,
    )
}
fn write(c: &NativeLibrary, h: &mut Host, l: InvocationLimits) -> NodeResult<OwnedOutputs> {
    c.invoke_exact(
        &c.exact_ref("write").unwrap(),
        Default::default(),
        NativeCallContext::Effect {
            host: h,
            capabilities: &grants(),
        },
        l,
    )
}
macro_rules! case {($name:ident,$body:block)=>{#[cfg_attr(target_arch="wasm32",wasm_bindgen_test::wasm_bindgen_test)]#[cfg_attr(not(target_arch="wasm32"),test)]fn $name()$body};}
case!(caught_permission_prevents_later_real_host_write, {
    let c = lib(spec(true, true), NativeInvoker::Effect(denied_then_write));
    let mut h = Host::default();
    let e = write(&c, &mut h, Default::default()).unwrap_err();
    assert_eq!(e.kind(), NodeErrorKind::PermissionDenied);
    assert_eq!((h.reads.get(), h.writes), (0, 0));
});
case!(caught_host_fault_is_sticky_but_next_call_has_fresh_state, {
    let c = lib(spec(false, true), NativeInvoker::Query(ignored_get));
    let h = Host {
        error: Some(NodeError::context_unavailable("actual Host fault")),
        ..Default::default()
    };
    let e = read(&c, &h, Default::default()).unwrap_err();
    assert_eq!(e.kind(), NodeErrorKind::ContextUnavailable);
    assert_eq!(h.reads.get(), 1);
    assert_eq!(e.message(), "actual Host fault");
    assert!(read(&c, &Host::default(), Default::default()).is_ok());
});
case!(
    caught_host_call_budget_preserves_first_effect_without_replay,
    {
        let c = lib(spec(true, true), NativeInvoker::Effect(three_writes));
        let mut h = Host::default();
        let e = write(
            &c,
            &mut h,
            InvocationLimits {
                host_calls: 1,
                ..Default::default()
            },
        )
        .unwrap_err();
        assert_eq!(e.kind(), NodeErrorKind::BudgetExceeded);
        assert_eq!(h.writes, 1);
        assert_eq!(h.value, ScalarValue::Number(0.1));
    }
);
case!(caught_nonfinite_read_and_write_do_not_become_success, {
    let c = lib(spec(false, true), NativeInvoker::Query(ignored_get));
    let h = Host {
        value: ScalarValue::Number(f64::NAN),
        ..Default::default()
    };
    assert_eq!(
        read(&c, &h, Default::default()).unwrap_err().kind(),
        NodeErrorKind::InvalidOutput
    );
    assert_eq!(h.reads.get(), 1);
    let c = lib(spec(true, true), NativeInvoker::Effect(invalid_write));
    let mut h = Host::default();
    assert_eq!(
        write(&c, &mut h, Default::default()).unwrap_err().kind(),
        NodeErrorKind::InvalidInput
    );
    assert_eq!(h.writes, 0);
});
case!(first_permission_is_not_overwritten_by_query_epoch_change, {
    let c = lib(spec(false, true), NativeInvoker::Query(ignored_get));
    let h = Host {
        read_cap: "ui.other",
        change_epoch: true,
        ..Default::default()
    };
    assert_eq!(
        read(&c, &h, Default::default()).unwrap_err().kind(),
        NodeErrorKind::PermissionDenied
    );
    assert_eq!(h.reads.get(), 0);
    let h = Host {
        change_epoch: true,
        ..Default::default()
    };
    assert_eq!(
        read(&c, &h, Default::default()).unwrap_err().kind(),
        NodeErrorKind::ContextUnavailable
    );
});
case!(oversized_host_error_is_bounded_before_sticky_copy, {
    let c = lib(spec(false, true), NativeInvoker::Query(ignored_get));
    let h = Host {
        error: Some(NodeError::context_unavailable("x".repeat(100_000))),
        ..Default::default()
    };
    let e = read(
        &c,
        &h,
        InvocationLimits {
            error_bytes: 128,
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(e.kind(), NodeErrorKind::BudgetExceeded);
    assert!(e.message().len() < 128);
    assert_eq!(h.reads.get(), 1);
});
case!(
    legacy_none_effect_shares_transfer_budget_and_fatal_between_get_and_set,
    {
        let mut s = spec(true, false);
        s.capabilities.push("ui.get_value".into());
        let c = lib(s, NativeInvoker::Effect(get_then_write));
        let mut h = Host {
            value: ScalarValue::String("x".repeat(64)),
            ..Default::default()
        };
        assert_eq!(
            write(
                &c,
                &mut h,
                InvocationLimits {
                    total_bytes: 16,
                    ..Default::default()
                }
            )
            .unwrap_err()
            .kind(),
            NodeErrorKind::BudgetExceeded
        );
        assert_eq!((h.reads.get(), h.writes), (1, 0));
    }
);
fn returned_business(_: &PreparedInputs, c: &QueryContext<'_>) -> NodeResult<OwnedOutputs> {
    let _ = c.get_bound_value();
    Err(NodeError::business(
        "org.example.bound.local",
        "declared local failure",
    ))
}
case!(
    context_system_failure_wins_over_a_declared_business_result,
    {
        let mut s = spec(false, true);
        s.errors.push(CallableErrorSpec {
            code: "org.example.bound.local".into(),
            name: "Local".into(),
            description: "".into(),
            retryable: false,
        });
        let c = lib(s, NativeInvoker::Query(returned_business));
        let h = Host {
            error: Some(NodeError::context_unavailable("first")),
            ..Default::default()
        };
        assert_eq!(
            read(&c, &h, Default::default()).unwrap_err().kind(),
            NodeErrorKind::ContextUnavailable
        );
        assert_eq!(
            read(&c, &Host::default(), Default::default())
                .unwrap_err()
                .kind(),
            NodeErrorKind::Business
        );
    }
);
case!(
    legacy_declared_host_business_can_still_be_handled_locally,
    {
        let mut s = spec(false, false);
        s.errors.push(CallableErrorSpec {
            code: "org.example.bound.local".into(),
            name: "Local".into(),
            description: "".into(),
            retryable: false,
        });
        let c = lib(s, NativeInvoker::Query(ignored_get));
        let h = Host {
            error: Some(NodeError::business("org.example.bound.local", "handled")),
            ..Default::default()
        };
        assert!(read(&c, &h, Default::default()).is_ok());
        assert_eq!(h.reads.get(), 2);
    }
);

case!(
    bound_context_canonical_has_an_independent_exact_byte_and_digest_vector,
    {
        let none = lib(spec(false, false), NativeInvoker::Query(ignored_get));
        let bound = lib(spec(false, true), NativeInvoker::Query(ignored_get));
        let none_bytes = canonical_contract_bytes(none.spec(), "read").unwrap();
        assert!(
            !String::from_utf8(none_bytes)
                .unwrap()
                .contains("host_context")
        );
        const EXPECTED: &str = r#"{"function":{"call_kind":"function","capabilities":["ui.get_value"],"determinism":"unspecified","effect":"query","errors":[],"host_context":{"kind":"bound_object","object_kind":"ui_widget"},"id":"read","inputs":[],"outputs":[{"constraints":{"kind":"none"},"key":"result","value_type":"number"}],"parameters":[],"query_epoch":"host_epoch","state_model":"invocation","version":"1.0.0"},"library":{"id":"org.example.bound","namespace":"bff7cbda-710b-4fbf-9747-50491377b323","version":"1.0.0"},"schema_id":"cell.blueprint_function_library","schema_version":1}"#;
        assert_eq!(
            canonical_contract_bytes(bound.spec(), "read").unwrap(),
            EXPECTED.as_bytes()
        );
        assert_eq!(
            contract_digest(bound.spec(), "read").unwrap(),
            "sha256:6cdafa9ed95e1d104311d4a1f9c1efaf46af95ac47c5de000438b2cf89932b4a"
        );
        assert_ne!(
            none.exact_ref("read").unwrap().identity.contract_digest,
            bound.exact_ref("read").unwrap().identity.contract_digest
        );
        let h = Host::default();
        assert_eq!(
            bound
                .invoke_exact(
                    &none.exact_ref("read").unwrap(),
                    Default::default(),
                    NativeCallContext::Query {
                        host: &h,
                        capabilities: &grants()
                    },
                    Default::default()
                )
                .unwrap_err()
                .kind(),
            NodeErrorKind::IdentityMismatch
        );
        assert_eq!(h.reads.get(), 0);
    }
);
case!(
    new_host_descriptor_is_closed_at_all_existing_task_profiles,
    {
        let bound = lib(spec(false, true), NativeInvoker::Query(ignored_get));
        let s = &bound.spec().functions[0];
        assert!(wire::encode_request(s, &CallArguments::default(), Default::default()).is_err());
        assert!(buffer::task_spec(s).is_err());
        assert!(
            guest::GuestLibrary::new(
                bound.spec().identity(),
                "Guest".into(),
                "".into(),
                vec![NativeCallable::new(
                    s.clone(),
                    NativeInvoker::Query(ignored_get)
                )]
            )
            .is_err()
        );
        assert!(
            NativeLibrary::new_typed(
                bound.spec().identity(),
                "Typed".into(),
                "".into(),
                vec![],
                vec![NativeCallable::new(
                    s.clone(),
                    NativeInvoker::Query(ignored_get)
                )],
                "bound-1".into(),
                vec![LibraryTarget::Native, LibraryTarget::Web]
            )
            .is_err()
        );
        assert!(
            bound
                .start_task_exact(
                    &bound.exact_ref("read").unwrap(),
                    Default::default(),
                    &grants(),
                    Default::default(),
                    TaskCancellation::new()
                )
                .is_err()
        );
    }
);

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn static_raw_context_is_rejected_even_with_compute_task_and_empty_capabilities() {
    const C: guest::StaticCallable = guest::StaticCallable {
        host_context: Some(HostContextSpec::BoundObject {
            object_kind: HostContextObjectKind::UiWidget,
        }),
        id: "raw",
        version: "1.0.0",
        name: "Raw",
        category: None,
        description: "",
        effect: CallableEffect::Compute,
        call_kind: CallableKind::Task,
        determinism: CallableDeterminism::InputDeterministic,
        query_epoch: QueryEpoch::None,
        state_model: CallableStateModel::Invocation,
        inputs: &[],
        parameters: &[],
        outputs: &[],
        capabilities: &[],
        errors: &[],
    };
    const L: guest::StaticLibrary = guest::StaticLibrary {
        id: "org.example.raw",
        namespace: "bff7cbda-710b-4fbf-9747-50491377b323",
        version: "1.0.0",
        name: "Raw",
        description: "",
        category: "",
        functions: &[C],
    };
    assert!(std::panic::catch_unwind(|| guest::raw_record_len(&L)).is_err());
    assert!(std::panic::catch_unwind(|| guest::buffer_raw_record_len(&L)).is_err());
}

case!(
    sticky_host_error_still_validates_field_ownership_and_input_context_is_not_a_pin,
    {
        let c = lib(spec(false, true), NativeInvoker::Query(ignored_get));
        let h = Host {
            error: Some(NodeError::context_unavailable("bad field").with_field("foreign")),
            ..Default::default()
        };
        assert_eq!(
            read(&c, &h, Default::default()).unwrap_err().kind(),
            NodeErrorKind::UndeclaredError
        );
        let h = Host::default();
        let mut args = CallArguments::default();
        args.inputs.insert(
            "context".into(),
            ScalarValue::String("ui_widget:forged".into()),
        );
        assert_eq!(
            c.invoke_exact(
                &c.exact_ref("read").unwrap(),
                args,
                NativeCallContext::Query {
                    host: &h,
                    capabilities: &grants()
                },
                Default::default()
            )
            .unwrap_err()
            .kind(),
            NodeErrorKind::InvalidInput
        );
        assert_eq!(h.reads.get(), 0);
    }
);

fn actual_read(_: &PreparedInputs, c: &QueryContext<'_>) -> NodeResult<OwnedOutputs> {
    OwnedOutputs::from_return(f64::from_value(&c.get_bound_value()?)?, &["result"])
}
fn actual_write(inputs: &PreparedInputs, c: &mut EffectContext<'_>) -> NodeResult<OwnedOutputs> {
    c.set_bound_value(ScalarValue::Number(inputs.get::<f64>("value")?))?;
    OwnedOutputs::from_return((), &[])
}
case!(
    bound_number_query_and_effect_use_real_host_values_without_a_context_pin,
    {
        let c = lib(spec(false, true), NativeInvoker::Query(actual_read));
        let h = Host::default();
        assert_eq!(
            read(&c, &h, Default::default()).unwrap().values()["result"],
            ScalarValue::Number(0.5)
        );
        assert_eq!(h.reads.get(), 1);
        assert!(c.spec().functions[0].inputs.is_empty());
        let mut s = spec(true, true);
        s.inputs.push(CallablePortSpec {
            key: "value".into(),
            name: "Value".into(),
            value_type: ScalarType::Number,
            default: None,
            constraints: ScalarConstraints::None,
        });
        let c = lib(s, NativeInvoker::Effect(actual_write));
        let mut h = Host::default();
        let mut args = CallArguments::default();
        args.inputs
            .insert("value".into(), ScalarValue::Number(0.75));
        let out = c
            .invoke_exact(
                &c.exact_ref("write").unwrap(),
                args,
                NativeCallContext::Effect {
                    host: &mut h,
                    capabilities: &grants(),
                },
                Default::default(),
            )
            .unwrap();
        assert!(out.values().is_empty());
        assert_eq!(h.value, ScalarValue::Number(0.75));
        assert_eq!(h.writes, 1);
        assert_eq!(c.spec().functions[0].inputs.len(), 1);
    }
);
