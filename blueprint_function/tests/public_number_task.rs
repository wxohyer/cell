#![cfg(feature = "macros")]
use cell_blueprint_function::*;
use std::{cell::Cell, collections::BTreeSet};
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
thread_local! {static FACTORIES:Cell<usize>=const{Cell::new(0)};}
#[blueprint_function(
    id = "write_number",
    version = "1.0.0",
    impure,
    call = "task",
    host_context = "ui_public_property_number",
    capabilities("ui.public_property.write"),
    inputs(value(id = "value"))
)]
fn write_number(context: OwnedTaskContext, value: f64) -> BlueprintTask<()> {
    FACTORIES.with(|count| count.set(count.get() + 1));
    context.public_number_write(value)
}
#[blueprint_function(
    id = "read_number",
    version = "1.0.0",
    pure,
    call = "function",
    reads = "host",
    host_context = "ui_public_property_number",
    capabilities("ui.public_property.read"),
    outputs(value(id = "value"))
)]
fn read_number(context: &QueryContext<'_>) -> NodeResult<f64> {
    f64::from_value(&context.get_bound_value()?)
}
blueprint_library! {id:"org.cell.ui_public_property",namespace:"687ec3d2-3de6-4ea6-927f-0d2310deef29",version:"1.0.0",functions:[read_number,write_number]}
fn start(limits: TaskLimits, cancel: TaskCancellation) -> NativeTask {
    let library = blueprint_library(
        "cell-ui-public-property-1",
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )
    .unwrap();
    let args = CallArguments {
        inputs: [("value".into(), ScalarValue::Number(-0.0))].into(),
        parameters: Default::default(),
    };
    library
        .start_task_exact(
            &library.exact_ref("write_number").unwrap(),
            args,
            &BTreeSet::from(["ui.public_property.write".into()]),
            limits,
            cancel,
        )
        .unwrap()
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn actual_factory_request_ack_and_one_terminal_poll() {
    let before = FACTORIES.with(Cell::get);
    let mut task = start(Default::default(), TaskCancellation::new());
    assert_eq!(FACTORIES.with(Cell::get), before + 1);
    assert_eq!(task.take_public_number_write_request(), None);
    assert!(matches!(
        task.poll(1),
        NativeTaskPoll::Pending { work_units: 1 }
    ));
    assert_eq!(
        task.take_public_number_write_request().unwrap().to_bits(),
        0.0f64.to_bits()
    );
    assert_eq!(task.take_public_number_write_request(), None);
    for _ in 0..3 {
        assert!(matches!(
            task.poll(256),
            NativeTaskPoll::Pending { work_units: 0 }
        ));
    }
    task.complete_public_number_write(Ok(())).unwrap();
    assert!(
        matches!(task.poll(1),NativeTaskPoll::Ready{result:Ok(output),..} if output.values().is_empty())
    );
    assert!(matches!(task.poll(1), NativeTaskPoll::Consumed));
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn typed_rejection_is_sticky_and_cancellation_cannot_publish_success() {
    let cancel = TaskCancellation::new();
    let mut task = start(Default::default(), cancel.clone());
    task.poll(1);
    task.take_public_number_write_request().unwrap();
    assert_eq!(
        task.reject_public_number_write(PublicNumberWriteFailure::PermissionDenied)
            .unwrap_err()
            .kind(),
        NodeErrorKind::PermissionDenied
    );
    cancel.cancel();
    assert!(
        matches!(task.poll(1),NativeTaskPoll::Ready{result:Err(e),..} if e.kind()==NodeErrorKind::PermissionDenied)
    );
    let cancel = TaskCancellation::new();
    let mut task = start(Default::default(), cancel.clone());
    task.poll(1);
    task.take_public_number_write_request().unwrap();
    cancel.cancel();
    assert_eq!(
        task.complete_public_number_write(Ok(()))
            .unwrap_err()
            .kind(),
        NodeErrorKind::Cancelled
    );
    assert!(
        matches!(task.poll(1),NativeTaskPoll::Ready{result:Err(e),..} if e.kind()==NodeErrorKind::Cancelled)
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn request_budget_and_duplicate_ack_fail_closed() {
    let mut limits = TaskLimits::default();
    limits.invocation.host_calls = 0;
    let mut task = start(limits, TaskCancellation::new());
    assert!(
        matches!(task.poll(1),NativeTaskPoll::Ready{result:Err(e),..} if e.kind()==NodeErrorKind::BudgetExceeded)
    );
    assert_eq!(task.take_public_number_write_request(), None);
    let mut task = start(Default::default(), TaskCancellation::new());
    task.poll(1);
    task.take_public_number_write_request().unwrap();
    task.complete_public_number_write(Ok(())).unwrap();
    assert_eq!(
        task.complete_public_number_write(Ok(()))
            .unwrap_err()
            .kind(),
        NodeErrorKind::InvalidContract
    );
    assert!(
        matches!(task.poll(1),NativeTaskPoll::Ready{result:Err(e),..} if e.kind()==NodeErrorKind::InvalidContract)
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn metadata_canonical_projection_and_guest_seal_share_one_context() {
    let library = blueprint_library(
        "cell-ui-public-property-1",
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )
    .unwrap();
    for spec in &library.spec().functions {
        assert_eq!(
            spec.host_context,
            Some(HostContextSpec::UiPublicPropertyNumber)
        );
        assert!(spec.parameters.is_empty());
        let bytes = canonical_contract_bytes(library.spec(), &spec.id).unwrap();
        let projection: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            projection["function"]["host_context"],
            serde_json::json!({"kind":"ui_public_property_number"})
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn public_context_canonical_bytes_and_digests_are_golden() {
    let library = blueprint_library(
        "cell-ui-public-property-1",
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )
    .unwrap();
    assert_eq!(canonical_contract_bytes(library.spec(),"read_number").unwrap(),r#"{"function":{"call_kind":"function","capabilities":["ui.public_property.read"],"determinism":"unspecified","effect":"query","errors":[],"host_context":{"kind":"ui_public_property_number"},"id":"read_number","inputs":[],"outputs":[{"constraints":{"kind":"none"},"key":"value","value_type":"number"}],"parameters":[],"query_epoch":"host_epoch","state_model":"invocation","version":"1.0.0"},"library":{"id":"org.cell.ui_public_property","namespace":"687ec3d2-3de6-4ea6-927f-0d2310deef29","version":"1.0.0"},"schema_id":"cell.blueprint_function_library","schema_version":1}"#.as_bytes());
    assert_eq!(
        contract_digest(library.spec(), "read_number").unwrap(),
        "sha256:0dff52dee84da8dfa133036e4628caae7a687d15a6043e2ff6987214b9a4262a"
    );
    assert_eq!(canonical_contract_bytes(library.spec(),"write_number").unwrap(),r#"{"function":{"call_kind":"task","capabilities":["ui.public_property.write"],"determinism":"unspecified","effect":"write","errors":[],"host_context":{"kind":"ui_public_property_number"},"id":"write_number","inputs":[{"constraints":{"kind":"none"},"key":"value","value_type":"number"}],"outputs":[],"parameters":[],"query_epoch":"none","state_model":"invocation","version":"1.0.0"},"library":{"id":"org.cell.ui_public_property","namespace":"687ec3d2-3de6-4ea6-927f-0d2310deef29","version":"1.0.0"},"schema_id":"cell.blueprint_function_library","schema_version":1}"#.as_bytes());
    assert_eq!(
        contract_digest(library.spec(), "write_number").unwrap(),
        "sha256:29bd42ff67b6c44eb3343e6195658f2c1c95b68853848de174dc032619f193c4"
    );
}

fn no_request_factory(_: &PreparedInputs, context: OwnedTaskContext) -> NodeResult<NativeTask> {
    Ok(context
        .finite_fold(1, (), |_, _, _| Ok(()), |_| ())
        .into_native(&[]))
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn writer_cannot_succeed_with_a_dummy_factory_or_ack_before_dispatch() {
    let original = blueprint_library(
        "cell-ui-public-property-1",
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )
    .unwrap();
    let spec = original
        .spec()
        .functions
        .iter()
        .find(|s| s.id == "write_number")
        .unwrap()
        .clone();
    let library = NativeLibrary::new(
        original.spec().identity(),
        "No request".into(),
        String::new(),
        vec![NativeCallable::new(
            spec.clone(),
            NativeInvoker::TaskFactory(no_request_factory),
        )],
        "cell-ui-public-property-1".into(),
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )
    .unwrap();
    let mut task = library
        .start_task_exact(
            &library.exact_ref("write_number").unwrap(),
            CallArguments {
                inputs: [("value".into(), ScalarValue::Number(1.0))].into(),
                parameters: Default::default(),
            },
            &["ui.public_property.write".into()].into(),
            Default::default(),
            TaskCancellation::new(),
        )
        .unwrap();
    assert!(
        matches!(task.poll(1),NativeTaskPoll::Ready { result: Err(e), .. } if e.kind() == NodeErrorKind::InvalidContract)
    );
    let mut task = start(Default::default(), TaskCancellation::new());
    assert_eq!(
        task.complete_public_number_write(Ok(()))
            .unwrap_err()
            .kind(),
        NodeErrorKind::InvalidContract
    );
    assert!(
        matches!(task.poll(1),NativeTaskPoll::Ready { result: Err(e), .. } if e.kind() == NodeErrorKind::InvalidContract)
    );
    assert!(
        guest::GuestLibrary::new(
            original.spec().identity(),
            "Guest".into(),
            String::new(),
            vec![NativeCallable::new(
                spec.clone(),
                NativeInvoker::TaskFactory(no_request_factory)
            )]
        )
        .is_err()
    );
    assert!(
        NativeLibrary::new_typed(
            original.spec().identity(),
            "Typed".into(),
            String::new(),
            vec![],
            vec![NativeCallable::new(
                spec,
                NativeInvoker::TaskFactory(no_request_factory)
            )],
            "cell-ui-public-property-1".into(),
            vec![LibraryTarget::Native, LibraryTarget::Web]
        )
        .is_err()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn untrusted_ack_diagnostic_is_bounded_before_the_sticky_failure_clone() {
    let mut task = start(Default::default(), TaskCancellation::new());
    task.poll(1);
    task.take_public_number_write_request().unwrap();
    let failure = task
        .complete_public_number_write(Err(NodeError::business("undeclared", "x".repeat(65536))))
        .unwrap_err();
    assert_eq!(failure.kind(), NodeErrorKind::BudgetExceeded);
    assert!(failure.message().len() <= 4096);
    assert!(
        matches!(task.poll(1),NativeTaskPoll::Ready{result:Err(e),..} if e.kind()==NodeErrorKind::BudgetExceeded)
    );
}

fn read_task_spec() -> CallableSpec {
    let original = blueprint_library(
        "cell-ui-public-property-1",
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )
    .unwrap();
    let mut spec = original
        .spec()
        .functions
        .iter()
        .find(|s| s.id == "read_number")
        .unwrap()
        .clone();
    spec.call_kind = CallableKind::Task;
    spec.effect = CallableEffect::Write;
    spec.query_epoch = QueryEpoch::None;
    spec
}

fn reader_library(spec: CallableSpec, invoker: NativeInvoker) -> NodeResult<NativeLibrary> {
    let original = blueprint_library(
        "cell-ui-public-property-1",
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )?;
    NativeLibrary::new(
        original.spec().identity(),
        "Number reader".into(),
        String::new(),
        vec![NativeCallable::new(spec, invoker)],
        "cell-ui-public-property-1".into(),
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )
}

fn start_reader(invoker: NativeInvoker, grants: &[&str]) -> NodeResult<NativeTask> {
    let library = reader_library(read_task_spec(), invoker)?;
    library.start_task_exact(
        &library.exact_ref("read_number").unwrap(),
        Default::default(),
        &grants.iter().map(|&s| s.to_owned()).collect(),
        Default::default(),
        TaskCancellation::new(),
    )
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn reader_requires_current_grant_then_exactly_one_request_and_typed_reply() {
    let reader = NativeInvoker::TaskFactory(|_, ctx| {
        FACTORIES.with(|count| count.set(count.get() + 1));
        Ok(ctx.public_number_read().into_native(&["value"]))
    });
    let before = FACTORIES.with(Cell::get);
    let error = start_reader(reader, &["animator.get_phase", "ui.public_property.write"])
        .err()
        .unwrap();
    assert_eq!(error.kind(), NodeErrorKind::PermissionDenied);
    assert_eq!(FACTORIES.with(Cell::get), before);

    let mut task = start_reader(reader, &["ui.public_property.read"]).unwrap();
    assert_eq!(FACTORIES.with(Cell::get), before + 1);
    assert!(!task.take_public_number_read_request());
    assert!(matches!(
        task.poll(1),
        NativeTaskPoll::Pending { work_units: 1 }
    ));
    assert_eq!(task.take_public_number_write_request(), None);
    assert!(task.take_public_number_read_request());
    assert!(!task.take_public_number_read_request());
    assert!(matches!(
        task.poll(1),
        NativeTaskPoll::Pending { work_units: 0 }
    ));
    task.complete_public_number_read(3.25).unwrap();
    assert!(matches!(
        task.poll(1),
        NativeTaskPoll::Ready { work_units: 1, result: Ok(out) }
            if out.values()["value"] == ScalarValue::Number(3.25)
    ));
    assert!(matches!(task.poll(1), NativeTaskPoll::Consumed));

    let mut task = start_reader(reader, &["ui.public_property.read"]).unwrap();
    task.poll(1);
    assert!(task.take_public_number_read_request());
    assert_eq!(
        task.complete_public_number_write(Ok(()))
            .unwrap_err()
            .kind(),
        NodeErrorKind::InvalidContract
    );
    assert!(
        matches!(task.poll(1), NativeTaskPoll::Ready { result: Err(e), .. }
        if e.kind() == NodeErrorKind::InvalidContract)
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn reader_rejects_fabricated_result_and_wrong_operations_even_with_extra_grants() {
    for invoker in [
        NativeInvoker::TaskFactory(|_, ctx| {
            Ok(ctx
                .finite_fold(1, (), |_, _, _| Ok(()), |_| 3.25)
                .into_native(&["value"]))
        }),
        NativeInvoker::TaskFactory(|_, ctx| Ok(ctx.public_number_write(3.25).into_native(&[]))),
        NativeInvoker::TaskFactory(|_, ctx| Ok(ctx.animator_read().into_native(&["value"]))),
        NativeInvoker::TaskFactory(|_, ctx| Ok(ctx.animator_seek(3.25).into_native(&[]))),
    ] {
        let mut task = start_reader(
            invoker,
            &[
                "ui.public_property.read",
                "ui.public_property.write",
                "animator.get_phase",
                "animator.seek",
            ],
        )
        .unwrap();
        assert!(
            matches!(task.poll(1), NativeTaskPoll::Ready { result: Err(e), .. }
            if e.kind() == NodeErrorKind::InvalidContract)
        );
        assert!(!task.take_public_number_read_request());
        assert_eq!(task.take_public_number_write_request(), None);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn extra_grants_do_not_enable_diagnostics_on_number_tasks() {
    for reader in [
        NativeInvoker::TaskFactory(|_, ctx| {
            let _ = ctx.log("undeclared");
            Ok(ctx.public_number_read().into_native(&["value"]))
        }),
        NativeInvoker::TaskFactory(|_, ctx| {
            Ok(ctx
                .public_number_read()
                .with_progress("undeclared")
                .into_native(&["value"]))
        }),
    ] {
        let error = start_reader(
            reader,
            &[
                "ui.public_property.read",
                task::LOG_CAPABILITY,
                task::PROGRESS_CAPABILITY,
                HOST_PROGRESS_CAPABILITY,
            ],
        )
        .err()
        .unwrap();
        assert_eq!(error.kind(), NodeErrorKind::PermissionDenied);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn legacy_animator_task_stays_unavailable_even_with_matching_number_signature() {
    let mut spec = read_task_spec();
    spec.host_context = Some(HostContextSpec::BoundObject {
        object_kind: HostContextObjectKind::Animator,
    });
    spec.capabilities = vec!["animator.get_phase".into()];
    let reader =
        NativeInvoker::TaskFactory(|_, ctx| Ok(ctx.animator_read().into_native(&["value"])));
    let error = reader_library(spec, reader).err().unwrap();
    assert_eq!(error.kind(), NodeErrorKind::InvalidContract);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn unaccepted_driver_cannot_take_or_acknowledge_the_factory_result_request() {
    thread_local! {
        static OTHER: std::cell::RefCell<Option<NativeTask>> = const { std::cell::RefCell::new(None) };
    }
    let reader = NativeInvoker::TaskFactory(|_, ctx| {
        OTHER.with(|slot| {
            slot.replace(Some(
                ctx.clone().public_number_read().into_native(&["value"]),
            ));
        });
        Ok(ctx.public_number_read().into_native(&["value"]))
    });
    let mut accepted = start_reader(reader, &["ui.public_property.read"]).unwrap();
    let mut other = OTHER.with(|slot| slot.take().unwrap());
    assert!(matches!(
        accepted.poll(1),
        NativeTaskPoll::Pending { work_units: 1 }
    ));
    assert!(!other.take_public_number_read_request());
    assert!(accepted.take_public_number_read_request());
    assert_eq!(
        other.complete_public_number_read(3.25).unwrap_err().kind(),
        NodeErrorKind::ContextUnavailable
    );
    assert!(
        matches!(accepted.poll(1), NativeTaskPoll::Ready { result: Err(e), .. }
        if e.kind() == NodeErrorKind::ContextUnavailable)
    );
}
