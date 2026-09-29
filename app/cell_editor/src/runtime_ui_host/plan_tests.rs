//! Move-only UI request plans keep author data and execution in the original services.
use super::*;
use crate::run_compile::RunEntryKind;
use crate::run_input::{FrozenRunInput, RunReadPolicy};
fn fixture() -> (
    RuntimeUiHost,
    RunSession,
    InvocationScope,
    FrozenResourceRef,
) {
    let mut ids = SystemIdGenerator;
    let project = ids.generate();
    let asset = ids.generate();
    let key = FrozenAssetKey {
        asset,
        pinned: None,
    };
    let document = ui_editor::layout_document::LayoutDocument::new_behavior_document(
        "plans",
        ui_editor::layout_document::UiLayoutNode::new("OverlayPanel"),
    );
    let bytes = ui_editor::UiProjectAdapter::behavior_authoring()
        .encode_layout(&document)
        .unwrap();
    let fingerprint = db::BlobId::for_bytes(&bytes);
    let frozen = Arc::new(FrozenRunInput {
        project,
        project_revision: cell_project::ProjectRevision::new(1),
        root: key,
        policy: RunReadPolicy::ConfirmedAuthor,
        assets: BTreeMap::from([(
            key,
            FrozenRunAsset {
                key,
                path: db::AssetPath::new("plans.eui").unwrap(),
                kind: db::AssetKind::Custom("ui".into()),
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
        floating: BTreeMap::from([(asset, key)]),
        payload_bytes_limit: 128 * 1024 * 1024,
        author_cursor: None,
    });
    let resource = frozen_reference(&frozen, asset, None).unwrap();
    let input = Arc::new(PreparedRunInput {
        trial_graph: None,
        frozen,
        entry: RunEntryKind::Ui,
        programs: Default::default(),
        resources: vec![resource],
        compiler_fingerprint: fingerprint,
        scenes: Default::default(),
    });
    let mut host = RuntimeUiHost::new(
        input,
        Arc::new(WidgetFactoryRegistry::default()),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        Theme::default(),
    );
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session.freeze_resources(vec![resource]).unwrap();
    let owner = session.create_owner(OwnerKind::Application, None).unwrap();
    session.prepare_owner(owner, &mut host).unwrap();
    session.mount_owner(owner, &mut host).unwrap();
    let program = Arc::new(blueprint::CompiledProgram::new(SourceOwner {
        project: project.into_raw(),
        resource: asset.into_raw(),
        definition: ids.generate(),
    }));
    let instance = session
        .register_instance(owner, program, Default::default(), &host)
        .unwrap();
    let scope = InvocationScope {
        run: owner.run,
        owner,
        instance,
        invocation: ids.generate(),
        task: ids.generate(),
    };
    (host, session, scope, resource)
}
fn call(scope: InvocationScope) -> EffectCallId {
    EffectCallId {
        invocation: scope.invocation,
        frame: SystemIdGenerator.generate(),
        node: "plan".into(),
        ordinal: 1,
    }
}
#[test]
fn extraction_is_fifo_once_and_create_does_not_install_or_attach_source() {
    let (mut host, session, scope, resource) = fixture();
    let first = host
        .begin_task(
            &scope,
            &call(scope),
            HostOperation::UiCreate,
            BTreeMap::from([("resource".into(), Value::Resource(resource))]),
        )
        .unwrap();
    let second = host
        .begin_task(
            &scope,
            &call(scope),
            HostOperation::UiCreate,
            BTreeMap::from([("resource".into(), Value::Resource(resource))]),
        )
        .unwrap();
    assert!(host.ui.is_empty());
    let plans = host.take_plans(&session);
    assert_eq!(plans.len(), 2);
    let RuntimeUiPlan::Create(a) = &plans[0] else {
        panic!("first create")
    };
    let RuntimeUiPlan::Create(b) = &plans[1] else {
        panic!("second create")
    };
    assert_eq!(a.ticket, first);
    assert_eq!(b.ticket, second);
    assert_eq!(a.resource, resource);
    assert_eq!(a.key, host.input.frozen.root);
    assert!(a.overrides.is_empty());
    assert!(host.ui.is_empty());
    assert!(host.take_plans(&session).is_empty());
}
#[test]
fn paused_close_only_drain_preserves_waiting_create_fifo() {
    let (mut host, mut session, scope, resource) = fixture();
    let first = host
        .begin_task(
            &scope,
            &call(scope),
            HostOperation::UiCreate,
            BTreeMap::from([("resource".into(), Value::Resource(resource))]),
        )
        .unwrap();
    host.enqueue(Pending::Close(RuntimeUiClosePlan {
        scope,
        owner: scope.owner,
    }))
    .unwrap();
    let second = host
        .begin_task(
            &scope,
            &call(scope),
            HostOperation::UiCreate,
            BTreeMap::from([("resource".into(), Value::Resource(resource))]),
        )
        .unwrap();
    session.pause().unwrap();
    let plans = host.take_plans(&session);
    assert_eq!(plans.len(), 1);
    assert!(matches!(plans[0], RuntimeUiPlan::Close(_)));
    assert_eq!(host.pending_len(), 2);
    session.resume().unwrap();
    let plans = host.take_plans(&session);
    let RuntimeUiPlan::Create(a) = &plans[0] else {
        panic!()
    };
    let RuntimeUiPlan::Create(b) = &plans[1] else {
        panic!()
    };
    assert_eq!((a.ticket, b.ticket), (first, second));
}
#[test]
fn composite_mount_context_preserves_reservation_and_rejects_retired_generation() {
    let (mut host, mut session, scope, resource) = fixture();
    let owner = host
        .prepare_instance(&mut session, scope.owner, resource, Default::default())
        .unwrap();
    let generation = host.reserve_mount(owner, "right").unwrap();
    let plan = RuntimeUiMountPlan {
        scope,
        owner,
        region: "right".into(),
        generation,
    };
    host.begin_mount_plan(&plan).unwrap();
    assert_eq!(host.mount_target, Some((owner, "right".into())));
    host.end_mount_plan();
    assert_eq!(host.mount_target, None);
    assert_eq!(host.regions["right"].reserved, Some(owner));
    host.set_region_size("right", Vec2::new(800., 600.))
        .unwrap();
    assert!(host.begin_mount_plan(&plan).is_err());
    assert_eq!(host.mount_target, None);
    session.destroy_owner(owner, &mut host).unwrap();
    assert_eq!(host.regions["right"].reserved, None);
}
