//! SDK-only Animator metadata/dispatch. Real Scene targets and playback are App gates.
#![cfg(feature = "macros")]
use cell_blueprint_function::*;
use std::{cell::Cell, collections::BTreeSet};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

type Seconds = f64;
type ReadResult = NodeResult<Seconds>;

#[blueprint_function(
    id = "read_seconds",
    version = "1.0.0",
    pure,
    call = "function",
    reads = "host",
    host_context = "animator",
    capabilities("animator.get_phase"),
    outputs(value(id = "value"))
)]
fn read_seconds(context: &QueryContext<'_>) -> ReadResult {
    Seconds::from_value(&context.get_bound_value()?)
}
#[blueprint_function(
    id = "seek_seconds",
    version = "1.0.0",
    impure,
    call = "function",
    reads = "host",
    host_context = "animator",
    capabilities("animator.seek"),
    inputs(value(id = "value"))
)]
fn seek_seconds(context: &mut EffectContext<'_>, value: Seconds) -> NodeResult<()> {
    context.set_bound_value(value.into_value()?)
}
blueprint_library! {
    id:"org.example.sdk_animator", namespace:"e8b3e350-4a1b-4d64-921a-e3aa5eae14ee",
    version:"1.0.0", functions:[read_seconds,seek_seconds],
}
fn library() -> NativeLibrary {
    blueprint_library(
        "sdk-animator-1",
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )
    .unwrap()
}
fn grants() -> BTreeSet<String> {
    ["animator.get_phase".into(), "animator.seek".into()].into()
}
fn input(value: f64) -> CallArguments {
    CallArguments {
        inputs: [("value".into(), ScalarValue::Number(value))].into(),
        parameters: Default::default(),
    }
}
#[derive(Default)]
struct Host {
    value: f64,
    reads: Cell<usize>,
    writes: usize,
    reject_read: bool,
}
impl BoundScalarQuery for Host {
    fn get_bound_value(&self) -> NodeResult<ScalarValue> {
        self.reads.set(self.reads.get() + 1);
        if self.reject_read {
            Err(NodeError::context_unavailable("Animator is unavailable"))
        } else {
            Ok(ScalarValue::Number(self.value))
        }
    }
    fn state_epoch(&self) -> u64 {
        1
    }
    fn read_capability(&self) -> &str {
        "animator.get_phase"
    }
}
impl BoundScalarEffect for Host {
    fn set_bound_value(&mut self, value: ScalarValue) -> NodeResult<()> {
        let ScalarValue::Number(value) = value else {
            panic!("only Number reaches Host")
        };
        self.writes += 1;
        self.value = value;
        Ok(())
    }
    fn write_capability(&self) -> &str {
        "animator.seek"
    }
}
fn replaced(spec: CallableSpec, invoker: NativeInvoker) -> NativeLibrary {
    NativeLibrary::new(
        library().spec().identity(),
        "Animator SDK test".into(),
        "".into(),
        vec![NativeCallable::new(spec, invoker)],
        "sdk-animator-1".into(),
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )
    .unwrap()
}
fn swallow_query(_: &PreparedInputs, context: &QueryContext<'_>) -> NodeResult<OwnedOutputs> {
    let _ = context.get_bound_value();
    let _ = context.get_bound_value();
    OwnedOutputs::from_return(0.0, &["value"])
}
fn read_then_seek(_: &PreparedInputs, context: &mut EffectContext<'_>) -> NodeResult<OwnedOutputs> {
    let _ = context.get_bound_value();
    let _ = context.set_bound_value(ScalarValue::Number(1.0));
    OwnedOutputs::from_return((), &[])
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn real_macro_animator_adapters_use_number_aliases_and_scoped_host() {
    let library = library();
    for function in &library.spec().functions {
        assert_eq!(
            function.host_context,
            Some(HostContextSpec::BoundObject {
                object_kind: HostContextObjectKind::Animator,
            })
        );
    }
    assert!(
        library.spec().functions[0].inputs.is_empty(),
        "Context is not a Pin"
    );
    assert_eq!(library.spec().functions[1].inputs.len(), 1);
    let mut host = Host {
        value: 0.25,
        ..Default::default()
    };
    let read = library.exact_ref("read_seconds").unwrap();
    let seek = library.exact_ref("seek_seconds").unwrap();
    let result = library
        .invoke_exact(
            &read,
            Default::default(),
            NativeCallContext::Query {
                host: &host,
                capabilities: &grants(),
            },
            Default::default(),
        )
        .unwrap()
        .into_values();
    assert_eq!(result["value"], ScalarValue::Number(0.25));
    library
        .invoke_exact(
            &seek,
            input(0.75),
            NativeCallContext::Effect {
                host: &mut host,
                capabilities: &grants(),
            },
            Default::default(),
        )
        .unwrap();
    assert_eq!(host.value, 0.75);
    assert_eq!(host.writes, 1);
    assert_eq!(host.reads.get(), 1);
    let error = library
        .invoke_exact(
            &read,
            Default::default(),
            NativeCallContext::None,
            Default::default(),
        )
        .unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::PermissionDenied);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn animator_first_host_fault_and_operation_permission_cannot_be_swallowed() {
    let source = library();
    let read = replaced(
        source.spec().functions[0].clone(),
        NativeInvoker::Query(swallow_query),
    );
    let host = Host {
        reject_read: true,
        ..Default::default()
    };
    let error = read
        .invoke_exact(
            &read.exact_ref("read_seconds").unwrap(),
            Default::default(),
            NativeCallContext::Query {
                host: &host,
                capabilities: &grants(),
            },
            Default::default(),
        )
        .unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::ContextUnavailable);
    assert_eq!(
        host.reads.get(),
        1,
        "second Host call must be short-circuited"
    );
    let seek = replaced(
        source.spec().functions[1].clone(),
        NativeInvoker::Effect(read_then_seek),
    );
    let mut host = Host::default();
    let seek_only = ["animator.seek".into()].into();
    let error = seek
        .invoke_exact(
            &seek.exact_ref("seek_seconds").unwrap(),
            input(0.75),
            NativeCallContext::Effect {
                host: &mut host,
                capabilities: &seek_only,
            },
            Default::default(),
        )
        .unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::PermissionDenied);
    assert_eq!(host.reads.get(), 0);
    assert_eq!(
        host.writes, 0,
        "undeclared read fatal must prevent a later seek"
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn animator_budget_and_nonfinite_values_do_not_reach_or_revive_host_calls() {
    let library = library();
    let host = Host::default();
    let error = library
        .invoke_exact(
            &library.exact_ref("read_seconds").unwrap(),
            Default::default(),
            NativeCallContext::Query {
                host: &host,
                capabilities: &grants(),
            },
            InvocationLimits {
                host_calls: 0,
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::BudgetExceeded);
    assert_eq!(host.reads.get(), 0);
    let mut host = Host::default();
    assert!(
        library
            .invoke_exact(
                &library.exact_ref("seek_seconds").unwrap(),
                input(f64::NAN),
                NativeCallContext::Effect {
                    host: &mut host,
                    capabilities: &grants(),
                },
                Default::default()
            )
            .is_err()
    );
    assert_eq!(host.writes, 0);
    let mut spec = library.spec().functions[0].clone();
    spec.host_context = Some(HostContextSpec::BoundObject {
        object_kind: HostContextObjectKind::UiWidget,
    });
    let other = replaced(spec, NativeInvoker::Query(swallow_query));
    let error = library
        .invoke_exact(
            &other.exact_ref("read_seconds").unwrap(),
            Default::default(),
            NativeCallContext::Query {
                host: &host,
                capabilities: &grants(),
            },
            Default::default(),
        )
        .unwrap_err();
    assert_eq!(error.kind(), NodeErrorKind::IdentityMismatch);
    assert_eq!(host.reads.get(), 0);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn animator_context_does_not_open_existing_wire_or_task_profiles() {
    let library = library();
    let spec = &library.spec().functions[0];
    assert!(wire::encode_request(spec, &CallArguments::default(), Default::default()).is_err());
    assert!(
        typed::wire::encode_request(library.spec(), spec, Default::default(), Default::default())
            .is_err()
    );
    assert!(buffer::task_spec(spec).is_err());
    assert!(
        guest::GuestLibrary::new(
            library.spec().identity(),
            "Guest".into(),
            "".into(),
            vec![NativeCallable::new(
                spec.clone(),
                NativeInvoker::Query(swallow_query)
            ),]
        )
        .is_err()
    );
    assert!(
        NativeLibrary::new_typed(
            library.spec().identity(),
            "Typed".into(),
            "".into(),
            vec![],
            vec![NativeCallable::new(
                spec.clone(),
                NativeInvoker::Query(swallow_query)
            )],
            "sdk-animator-1".into(),
            vec![LibraryTarget::Native, LibraryTarget::Web],
        )
        .is_err()
    );
    assert!(
        library
            .start_task_exact(
                &library.exact_ref("read_seconds").unwrap(),
                Default::default(),
                &grants(),
                Default::default(),
                TaskCancellation::new()
            )
            .is_err()
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn animator_raw_static_descriptor_is_rejected_before_guest_encoding() {
    const CALL: guest::StaticCallable = guest::StaticCallable {
        host_context: Some(HostContextSpec::BoundObject {
            object_kind: HostContextObjectKind::Animator,
        }),
        id: "task",
        version: "1.0.0",
        name: "Task",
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
    const LIBRARY: guest::StaticLibrary = guest::StaticLibrary {
        id: "org.example.raw_animator",
        namespace: "e8b3e350-4a1b-4d64-921a-e3aa5eae14ee",
        version: "1.0.0",
        name: "Raw",
        description: "",
        category: "",
        functions: &[CALL],
    };
    assert!(std::panic::catch_unwind(|| guest::raw_record_len(&LIBRARY)).is_err());
    assert!(std::panic::catch_unwind(|| guest::buffer_raw_record_len(&LIBRARY)).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn animator_canonical_projection_has_an_independent_exact_byte_vector() {
    const EXPECTED: &str = r#"{"function":{"call_kind":"function","capabilities":["animator.get_phase"],"determinism":"unspecified","effect":"query","errors":[],"host_context":{"kind":"bound_object","object_kind":"animator"},"id":"read_seconds","inputs":[],"outputs":[{"constraints":{"kind":"none"},"key":"value","value_type":"number"}],"parameters":[],"query_epoch":"host_epoch","state_model":"invocation","version":"1.0.0"},"library":{"id":"org.example.sdk_animator","namespace":"e8b3e350-4a1b-4d64-921a-e3aa5eae14ee","version":"1.0.0"},"schema_id":"cell.blueprint_function_library","schema_version":1}"#;
    let library = library();
    assert_eq!(
        canonical_contract_bytes(library.spec(), "read_seconds").unwrap(),
        EXPECTED.as_bytes()
    );
    assert_eq!(
        contract_digest(library.spec(), "read_seconds").unwrap(),
        "sha256:55c03c3ba66b7f950dee19a874e52341a5d500a83e61488d5c7d52810a5d50ca"
    );
}
