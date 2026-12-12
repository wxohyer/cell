use super::*;
fn task_library() -> LibrarySpec {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.functions[0].call_kind = CallableKind::Task;
    library
}

#[test]
fn public_number_operation_requires_the_exact_declaration_even_before_registration() {
    for read in [true, false] {
        let mut library = task_library();
        let spec = &mut library.functions[0];
        spec.host_context = Some(HostContextSpec::UiPublicPropertyNumber);
        spec.effect = CallableEffect::Write;
        spec.determinism = CallableDeterminism::Unspecified;
        let (required, opposite) = if read {
            spec.inputs.clear();
            ("ui.public_property.read", "ui.public_property.write")
        } else {
            spec.inputs.truncate(1);
            spec.outputs.clear();
            ("ui.public_property.write", "ui.public_property.read")
        };
        for (capabilities, accepted) in [
            (vec![required], true),
            (vec![], false),
            (vec![opposite], false),
            (vec![required, opposite], false),
            (vec![required, LOG_CAPABILITY], false),
            (vec![HOST_PROGRESS_CAPABILITY], false),
        ] {
            library.functions[0].capabilities =
                capabilities.into_iter().map(str::to_owned).collect();
            assert_eq!(TaskContract::check(&library.functions[0]).is_ok(), accepted);
            assert_eq!(library.validate(Default::default()).is_ok(), accepted);
        }
    }
}

#[test]
fn host_milestone_limit_wins_in_either_declaration_order() {
    let mut library = task_library();
    let spec = &mut library.functions[0];
    for capabilities in [
        [HOST_PROGRESS_CAPABILITY, PROGRESS_CAPABILITY],
        [PROGRESS_CAPABILITY, HOST_PROGRESS_CAPABILITY],
    ] {
        spec.capabilities = capabilities.into_iter().map(str::to_owned).collect();
        let mut task = TaskContract::check(spec)
            .unwrap()
            .start(
                Default::default(),
                Default::default(),
                TaskCancellation::new(),
                |_, ctx| {
                    Ok(ctx
                        .finite_fold(100, (), |_, _, _| Ok(()), |_| 1.0f64)
                        .with_progress("work")
                        .into_native(&["result"]))
                },
            )
            .unwrap();
        assert!(matches!(
            task.poll(100),
            NativeTaskPoll::Ready { result: Ok(_), .. }
        ));
        assert_eq!(
            task.drain_observations().len(),
            host_task::MAX_HOST_REQUESTS as usize
        );
    }
}

#[test]
fn fold_consumes_state_and_finish_together() {
    let c = context(Default::default());
    let mut task = c.clone().finite_fold(
        1,
        0i64,
        |_, state, _| {
            *state += 1;
            Ok(())
        },
        |state| state,
    );
    task.fold.step(&c).unwrap();
    assert_eq!(task.fold.finish().unwrap(), 1);
    assert_eq!(
        task.fold.finish().unwrap_err().kind(),
        NodeErrorKind::InvalidContract
    );
    assert_eq!(
        task.fold.step(&c).unwrap_err().kind(),
        NodeErrorKind::InvalidContract
    );
}

fn context(limits: TaskLimits) -> OwnedTaskContext {
    OwnedTaskContext(Rc::new(RefCell::new(State {
        budget: ValueBudget::new(limits.invocation),
        diagnostics: Diagnostics {
            log: true,
            ..Default::default()
        },
        limits,
        cancellation: TaskCancellation::new(),
        fatal: None,
        sequence: 0,
        observation_bytes: 0,
        work_units: 0,
        outbox: Vec::new(),
        exchange: NumberExchange::NotRequired,
    })))
}
#[test]
fn unaccepted_driver_runs_no_algorithm_and_poison_is_shared() {
    let c = context(Default::default());
    let steps = Rc::new(Cell::new(0));
    let ran = steps.clone();
    let mut t = c
        .clone()
        .finite_fold(
            2,
            0,
            move |ctx, _, _| {
                ran.set(ran.get() + 1);
                ctx.log("must not run")
            },
            |_| 1i64,
        )
        .into_native(&["out"]);
    assert!(
        matches!(t.poll(256),NativeTaskPoll::Ready{work_units:0,result:Err(e)} if e.kind()==NodeErrorKind::ContextUnavailable)
    );
    assert_eq!(steps.get(), 0);
    assert!(t.drain_observations().is_empty());
    assert_eq!(
        c.check().unwrap_err().kind(),
        NodeErrorKind::ContextUnavailable
    );
    assert!(matches!(t.poll(1), NativeTaskPoll::Consumed));
}
#[test]
fn unaccepted_driver_leaves_the_shared_observation_queue_intact() {
    let context = context(Default::default());
    context.log("factory started").unwrap();
    let mut other = context
        .clone()
        .finite_fold(1, (), |_, _, _| Ok(()), |_| 1i64)
        .into_native(&["out"]);
    assert!(other.drain_observations().is_empty());
    assert_eq!(context.0.borrow().outbox.len(), 1);
}

#[test]
fn independent_folds_share_work_ledger_even_at_private_driver_boundary() {
    let c = context(TaskLimits {
        max_total_units: 2,
        ..Default::default()
    });
    let mut a = c.clone().finite_fold(2, 0, |_, _, _| Ok(()), |_| 1i64);
    let mut b = c.clone().finite_fold(2, 0, |_, _, _| Ok(()), |_| 1i64);
    c.reserve_work_unit().unwrap();
    a.fold.step(&c).unwrap();
    c.reserve_work_unit().unwrap();
    b.fold.step(&c).unwrap();
    assert_eq!(
        c.reserve_work_unit().unwrap_err().kind(),
        NodeErrorKind::BudgetExceeded
    );
    assert_eq!(a.fold.completed(), 1);
    assert_eq!(b.fold.completed(), 1);
}
#[test]
fn call_identity_rejects_task_from_another_factory() {
    thread_local! { static OLD:RefCell<Option<OwnedTaskContext>>=const{RefCell::new(None)}; }
    fn factory(_: &PreparedInputs, c: OwnedTaskContext) -> NodeResult<NativeTask> {
        let old = OLD.with(|s| s.replace(Some(c.clone())));
        Ok(old
            .unwrap_or(c)
            .finite_fold(1, 0, |_, _, _| Ok(()), |_| 1i64)
            .into_native(&["result"]))
    }
    let library = task_library();
    let spec = &library.functions[0];
    let _ = TaskContract::check(spec)
        .unwrap()
        .start(
            Default::default(),
            Default::default(),
            TaskCancellation::new(),
            factory,
        )
        .unwrap();
    let error = TaskContract::check(spec)
        .unwrap()
        .start(
            Default::default(),
            Default::default(),
            TaskCancellation::new(),
            factory,
        )
        .err()
        .unwrap();
    assert_eq!(error.kind(), NodeErrorKind::IdentityMismatch);
}
