use super::*;
#[test]
fn host_semantic_automation_routes_fifo_counter_and_preserves_formal_author_baseline() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let before = f.baseline();
        let mut host = f.host();
        let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let a = run.root_owner();
        let ia = run.root_instance().unwrap();
        let resource = frozen_reference(&f.prepared.frozen, f.asset, None).unwrap();
        let app = run.application_owner();
        let b = host
            .prepare_instance(run.session_mut(), app, resource, Default::default())
            .unwrap();
        host.mount_prepared(run.session_mut(), b, "right").unwrap();
        let ib = host.behavior_instance(b).unwrap().unwrap();
        host.synchronize_gate(RunState::Running).unwrap();
        host.arrange(a, Vec2::new(800., 600.)).unwrap();
        host.arrange(b, Vec2::new(800., 600.)).unwrap();
        let object = host.widget_handle(a, f.button).unwrap();
        let wrong = host.widget_handle(b, f.button).unwrap();
        let old = RuntimeUiHostTarget {
            object,
            generation: host.observe_automation(a).unwrap().generation,
        };
        let forged = RuntimeUiHostTarget {
            object: wrong,
            generation: old.generation.clone(),
        };
        assert!(
            host.perform_automation(
                run.session_mut(),
                &forged,
                RuntimeUiAutomationAction::Activate
            )
            .is_err()
        );
        for _ in 0..3 {
            let target = RuntimeUiHostTarget {
                object,
                generation: host.observe_automation(a).unwrap().generation,
            };
            let frame = host
                .perform_automation(
                    run.session_mut(),
                    &target,
                    RuntimeUiAutomationAction::Activate,
                )
                .unwrap();
            assert_eq!(frame.events.len(), 1);
            assert_eq!(frame.events[0].kind, RuntimeUiEventKind::Activated);
            run.tick(Duration::from_millis(16), &mut host).unwrap();
        }
        assert!(
            host.perform_automation(run.session_mut(), &old, RuntimeUiAutomationAction::Activate)
                .is_err()
        );
        assert_eq!(
            run.session().variable(ia, f.counter).unwrap(),
            Value::Float(3.)
        );
        assert_eq!(
            run.session().variable(ib, f.counter).unwrap(),
            Value::Float(0.)
        );
        assert_eq!(host.driver(a).unwrap().get_text(f.label).unwrap(), "3");
        assert_eq!(f.baseline(), before);
        run.pause().unwrap();
        let target = RuntimeUiHostTarget {
            object,
            generation: host.observe_automation(a).unwrap().generation,
        };
        assert!(
            host.perform_automation(
                run.session_mut(),
                &target,
                RuntimeUiAutomationAction::Activate
            )
            .is_err()
        );
        assert_eq!(f.baseline(), before);
    });
}
