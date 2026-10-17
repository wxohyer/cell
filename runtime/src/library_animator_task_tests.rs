//! Original VM suspension/plan/registry tests. The scalar model is controlled;
//! actual Scene playback and guest process acceptance remain App/platform gates.
use super::*;
fn suspended(write: bool) -> (Fixture, LibraryAnimatorTaskPermit) {
    let mut f = fixture_model_async(
        false,
        HostContextObjectKind::Animator,
        OwnerKind::Scene,
        ResourceKind::Scene,
        None,
        false,
        true,
    );
    let key = if write { f.effect } else { f.query };
    f.start(key);
    for _ in 0..64 {
        f.session.tick(Duration::ZERO, &mut f.host).unwrap();
        if let Some(ticket) = f.host.animator_tickets.first() {
            let permit = f
                .session
                .prepare_library_animator_task(*ticket, &f.host)
                .unwrap();
            return (f, permit);
        }
    }
    panic!("actual Animator Task did not suspend")
}
#[test]
fn owned_permit_recreates_short_proof_once_and_cannot_complete_before_operation() {
    let (mut f, permit) = suspended(false);
    let ticket = permit.ticket();
    assert!(
        f.session
            .complete_library_task(ticket, Ok(Default::default()))
            .is_err()
    );
    assert_eq!(
        f.session
            .perform_library_animator_task(
                &permit,
                LibraryAnimatorTaskOperation::ReadSeconds,
                &mut f.host
            )
            .unwrap(),
        0.25
    );
    assert_eq!(f.host.seen.len(), 1);
    assert!(
        f.session
            .perform_library_animator_task(
                &permit,
                LibraryAnimatorTaskOperation::ReadSeconds,
                &mut f.host
            )
            .is_err()
    );
    assert_eq!(f.host.seen.len(), 1);
    assert_eq!(f.host.values[&f.other], 88.0);
    f.session.stop(&mut f.host);
    assert!(
        f.session
            .revalidate_library_animator_task(&permit, &f.host)
            .is_err()
    );
}
#[test]
fn full_plan_object_current_grant_and_pause_are_revalidated_without_retargeting() {
    for corrupt in 0..4 {
        let (mut f, permit) = suspended(false);
        match corrupt {
            0 => {
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .binding_plan
                    .as_mut()
                    .unwrap()
                    .initial_values
                    .insert(SystemIdGenerator.generate(), Value::Float(1.0));
            }
            1 => {
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .bindings
                    .insert(f.binding, Value::Handle(RuntimeHandle::Object(f.other)));
            }
            2 => f.host.deny = true,
            _ => f.session.pause().unwrap(),
        };
        assert!(
            f.session
                .perform_library_animator_task(
                    &permit,
                    LibraryAnimatorTaskOperation::ReadSeconds,
                    &mut f.host
                )
                .is_err()
        );
        assert!(f.host.seen.is_empty());
        assert_eq!(f.host.values[&f.target], 0.25);
    }
}
#[test]
fn seek_epochs_reserve_before_callback_and_invalidate_even_after_partial_failure() {
    for fail in [false, true] {
        let (mut f, permit) = suspended(true);
        f.host.fail_write = fail;
        let before = f.session.query_epoch;
        let result = f.session.perform_library_animator_task(
            &permit,
            LibraryAnimatorTaskOperation::SeekSeconds(0.5),
            &mut f.host,
        );
        assert_eq!(result.is_err(), fail);
        assert_eq!(f.host.values[&f.target], 0.5);
        assert_eq!(f.host.values[&f.other], 88.0);
        assert_eq!(f.session.query_epoch, before + 1);
        assert_eq!(f.session.instance(f.instance).unwrap().state_epoch, 1);
        assert!(
            f.session
                .perform_library_animator_task(
                    &permit,
                    LibraryAnimatorTaskOperation::SeekSeconds(0.6),
                    &mut f.host
                )
                .is_err()
        );
        assert_eq!(f.host.seen.len(), 1);
    }
    let (mut f, permit) = suspended(true);
    f.session.query_epoch = u64::MAX;
    assert_eq!(
        f.session
            .perform_library_animator_task(
                &permit,
                LibraryAnimatorTaskOperation::SeekSeconds(0.5),
                &mut f.host
            )
            .unwrap_err()
            .kind,
        LibraryCallErrorKind::Budget
    );
    assert!(f.host.seen.is_empty());
    assert_eq!(f.host.values[&f.target], 0.25);
}
#[test]
fn scope_kind_range_wrong_operation_and_cancel_are_fail_closed() {
    let (mut f, permit) = suspended(false);
    assert!(
        f.session
            .perform_library_animator_task(
                &permit,
                LibraryAnimatorTaskOperation::SeekSeconds(0.5),
                &mut f.host
            )
            .is_err()
    );
    assert!(f.host.seen.is_empty());
    let (mut f, permit) = suspended(true);
    assert_eq!(
        f.session
            .perform_library_animator_task(
                &permit,
                LibraryAnimatorTaskOperation::SeekSeconds(-1.0),
                &mut f.host
            )
            .unwrap_err()
            .kind,
        LibraryCallErrorKind::Input
    );
    assert_eq!(f.host.values[&f.target], 0.25);
    assert!(
        f.session
            .complete_library_task(permit.ticket(), Ok(Default::default()))
            .is_err()
    );
    let mut f = fixture_model_async(
        false,
        HostContextObjectKind::Animator,
        OwnerKind::Prefab,
        ResourceKind::Prefab,
        None,
        false,
        true,
    );
    f.start(f.query);
    for _ in 0..16 {
        f.session.tick(Duration::ZERO, &mut f.host).unwrap();
    }
    assert!(f.host.animator_tickets.is_empty());
    assert!(f.host.seen.is_empty());
}
#[test]
fn another_synchronous_owner_segment_defers_the_async_operation_without_epoch_or_effect() {
    let (mut f, permit) = suspended(true);
    f.session.limits.frame_steps = 1;
    f.session.limits.owner_slice_steps = 1;
    f.start(f.query);
    f.session.tick(Duration::ZERO, &mut f.host).unwrap();
    assert!(
        !f.session
            .library_animator_task_ready(&permit, &f.host)
            .unwrap()
    );
    assert_eq!(
        f.session
            .perform_library_animator_task(
                &permit,
                LibraryAnimatorTaskOperation::SeekSeconds(0.5),
                &mut f.host
            )
            .unwrap_err()
            .kind,
        LibraryCallErrorKind::Unavailable
    );
    assert!(f.host.seen.is_empty());
    assert_eq!(f.session.query_epoch, 0);
    for _ in 0..16 {
        f.session.tick(Duration::ZERO, &mut f.host).unwrap();
        if f.session
            .library_animator_task_ready(&permit, &f.host)
            .unwrap()
        {
            break;
        }
    }
    assert!(
        f.session
            .library_animator_task_ready(&permit, &f.host)
            .unwrap()
    );
    f.session
        .perform_library_animator_task(
            &permit,
            LibraryAnimatorTaskOperation::SeekSeconds(0.5),
            &mut f.host,
        )
        .unwrap();
    assert_eq!(f.host.seen.len(), 1);
}
