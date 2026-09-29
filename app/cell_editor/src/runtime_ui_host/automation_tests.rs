use super::*;
fn refreshing_ui5() -> (RuntimeUiHost, ApplicationRun, UiNodeId, UiNodeId) {
    use ui_editor::layout_document::{LayoutDocument, UiLayoutNode};
    let registry = WidgetFactoryRegistry::default();
    let mut document =
        LayoutDocument::new_resource_document("live control", UiLayoutNode::new("OverlayPanel"));
    let root = document.root;
    let mut nodes = Vec::new();
    for (index, (tag, text, left)) in [
        ("Label", "180", 0.),
        ("Button", "Pause", 220.),
        ("Slider", "", 420.),
    ]
    .into_iter()
    .enumerate()
    {
        let mut node = UiLayoutNode::new(tag);
        node.text = text.into();
        nodes.push(
            document
                .add_node(
                    root,
                    index,
                    node,
                    eui::OverlaySlot {
                        item: eui::ItemLayout {
                            size: eui::LayoutSize {
                                width: eui::LayoutLength::Pixels(120.),
                                height: eui::LayoutLength::Pixels(32.),
                            },
                            margin: eui::Insets {
                                left,
                                ..Default::default()
                            },
                            ..Default::default()
                        },
                        ..Default::default()
                    }
                    .into(),
                    &registry,
                    Default::default(),
                )
                .unwrap(),
        );
    }
    let bytes = UiProjectAdapter::composition_authoring()
        .encode_layout(&document)
        .unwrap();
    let mut ids = SystemIdGenerator;
    let project = ids.generate();
    let asset = ids.generate();
    let key = FrozenAssetKey {
        asset,
        pinned: None,
    };
    let fingerprint = BlobId::for_bytes(&bytes);
    let frozen = Arc::new(FrozenRunInput {
        project,
        project_revision: ProjectRevision::new(1),
        root: key,
        policy: RunReadPolicy::ConfirmedAuthor,
        assets: BTreeMap::from([(
            key,
            FrozenRunAsset {
                key,
                path: db::AssetPath::new("Controls.eui").unwrap(),
                kind: AssetKind::Custom("ui".into()),
                domain: "cell.ui".into(),
                saved_revision: None,
                author_revision: Some(0),
                dirty: false,
                bytes: Arc::new(bytes),
                fingerprint,
                references: vec![],
                blobs: Default::default(),
            },
        )]),
        fingerprint,
        floating: [(asset, key)].into(),
        payload_bytes_limit: 128 * 1024 * 1024,
        author_cursor: None,
    });
    let prepared = Arc::new(prepare_run(frozen, &blueprint::builtin_operation_specs()).unwrap());
    let mut host = RuntimeUiHost::new(
        prepared.clone(),
        Arc::new(registry),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        Theme::default(),
    );
    host.set_region_size("main", Vec2::new(800., 600.)).unwrap();
    let run = ApplicationRun::start(prepared, &mut host).unwrap();
    let owner = run.root_owner();
    host.arrange(owner, Vec2::new(800., 600.)).unwrap();
    (host, run, nodes[0], nodes[1])
}

#[test]
fn unrelated_model_text_refresh_keeps_stable_pause_focus_and_activate_available() {
    let (mut host, mut run, label, pause) = refreshing_ui5();
    let owner = run.root_owner();
    let before = host.observe_automation(owner).unwrap();
    let button = before
        .nodes
        .iter()
        .find(|node| node.source == pause)
        .unwrap()
        .clone();
    let target = RuntimeUiHostTarget {
        object: button.object,
        generation: button.input_generation.clone(),
    };
    host.driver_mut(owner)
        .unwrap()
        .set_text(label, "529")
        .unwrap();
    host.arrange(owner, Vec2::new(800., 600.)).unwrap();
    let after = host.observe_automation(owner).unwrap();
    assert_eq!(
        after
            .nodes
            .iter()
            .find(|node| node.source == pause)
            .unwrap(),
        &button
    );
    assert_ne!(
        before.generation, after.generation,
        "owner observation still reports changed display"
    );
    let strict_owner = RuntimeUiHostTarget {
        object: button.object,
        generation: before.generation,
    };
    assert!(
        host.perform_automation(
            run.session_mut(),
            &strict_owner,
            RuntimeUiAutomationAction::Focus
        )
        .is_err()
    );
    host.perform_automation(run.session_mut(), &target, RuntimeUiAutomationAction::Focus)
        .unwrap();
    let snapshot = host.observe_automation(owner).unwrap();
    let target = RuntimeUiHostTarget {
        object: button.object,
        generation: snapshot
            .nodes
            .iter()
            .find(|node| node.object == button.object)
            .unwrap()
            .input_generation
            .clone(),
    };
    host.driver_mut(owner)
        .unwrap()
        .set_text(label, "530")
        .unwrap();
    host.arrange(owner, Vec2::new(800., 600.)).unwrap();
    let frame = host
        .perform_automation(
            run.session_mut(),
            &target,
            RuntimeUiAutomationAction::Activate,
        )
        .unwrap();
    assert!(
        frame
            .events
            .iter()
            .any(|event| event.source == pause && event.kind == RuntimeUiEventKind::Activated)
    );
}
fn pause_token(host: &RuntimeUiHost, owner: OwnerHandle, pause: UiNodeId) -> RuntimeUiHostTarget {
    let snapshot = host.observe_automation(owner).unwrap();
    let node = snapshot
        .nodes
        .iter()
        .find(|node| node.source == pause)
        .unwrap();
    RuntimeUiHostTarget {
        object: node.object,
        generation: node.input_generation.clone(),
    }
}
#[test]
fn target_input_lease_accepts_other_control_values_but_rejects_target_semantics_and_scope_changes()
{
    let (mut host, mut run, _, pause) = refreshing_ui5();
    let owner = run.root_owner();
    let slider = host
        .observe_automation(owner)
        .unwrap()
        .nodes
        .into_iter()
        .find(|node| node.tag == "Slider")
        .unwrap()
        .source;
    let token = pause_token(&host, owner, pause);
    host.driver_mut(owner)
        .unwrap()
        .set_value(slider, eui::UiValue::Number(0.75))
        .unwrap();
    host.arrange(owner, Vec2::new(800., 600.)).unwrap();
    assert_eq!(pause_token(&host, owner, pause), token);
    host.perform_automation(run.session_mut(), &token, RuntimeUiAutomationAction::Focus)
        .unwrap();
    assert!(
        host.perform_automation(run.session_mut(), &token, RuntimeUiAutomationAction::Focus)
            .is_err(),
        "accepted input retires prior focus/input lease"
    );
    let token = pause_token(&host, owner, pause);
    host.driver_mut(owner)
        .unwrap()
        .set_text(pause, "Resume")
        .unwrap();
    assert!(
        host.perform_automation(
            run.session_mut(),
            &token,
            RuntimeUiAutomationAction::Activate
        )
        .is_err()
    );
    host.driver_mut(owner)
        .unwrap()
        .set_text(pause, "Pause")
        .unwrap();
    let token = pause_token(&host, owner, pause);
    host.driver_mut(owner)
        .unwrap()
        .set_enabled(pause, false)
        .unwrap();
    assert!(
        host.perform_automation(
            run.session_mut(),
            &token,
            RuntimeUiAutomationAction::Activate
        )
        .is_err()
    );
    host.driver_mut(owner)
        .unwrap()
        .set_enabled(pause, true)
        .unwrap();
    let token = pause_token(&host, owner, pause);
    host.driver_mut(owner)
        .unwrap()
        .set_visible(pause, false)
        .unwrap();
    assert!(
        host.perform_automation(
            run.session_mut(),
            &token,
            RuntimeUiAutomationAction::Activate
        )
        .is_err()
    );
    host.driver_mut(owner)
        .unwrap()
        .set_visible(pause, true)
        .unwrap();
    host.arrange(owner, Vec2::new(800., 600.)).unwrap();
    let token = pause_token(&host, owner, pause);
    host.set_region_size("main", Vec2::new(900., 600.)).unwrap();
    assert!(
        host.perform_automation(
            run.session_mut(),
            &token,
            RuntimeUiAutomationAction::Activate
        )
        .is_err()
    );
    let token = pause_token(&host, owner, pause);
    host.driver_mut(owner).unwrap().focus(slider).unwrap();
    assert!(
        host.perform_automation(
            run.session_mut(),
            &token,
            RuntimeUiAutomationAction::Activate
        )
        .is_err()
    );
    let token = pause_token(&host, owner, pause);
    let mut foreign = token.clone();
    foreign.object.owner.generation += 1;
    assert!(
        host.perform_automation(
            run.session_mut(),
            &foreign,
            RuntimeUiAutomationAction::Activate
        )
        .is_err()
    );
    run.pause().unwrap();
    assert!(
        host.perform_automation(
            run.session_mut(),
            &token,
            RuntimeUiAutomationAction::Activate
        )
        .is_err()
    );
    run.stop(&mut host);
    assert!(
        host.perform_automation(
            run.session_mut(),
            &token,
            RuntimeUiAutomationAction::Activate
        )
        .is_err()
    );
}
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
