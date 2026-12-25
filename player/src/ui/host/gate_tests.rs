//! Real retained UI and canonical clipboard/AX flows; no editor or platform adapter.
use super::*;
use crate::{ApplicationRun, prepared::*};
use eui::{SemanticsAction, SemanticsActionRequest};

pub(super) fn fixture() -> (RuntimeUiHost, ApplicationRun<PreparedRunInput>, UiNodeId) {
    let (raw, _) = crate::tests::fixture();
    let key = FrozenAssetKey {
        asset: db::AssetId::from_raw(raw.root.asset),
        pinned: raw.root.pinned.map(db::AssetRevisionId::from_raw),
    };
    let source = FrozenResourceRef {
        kind: ResourceKind::Ui,
        ..raw.assets[&raw.root].source
    };
    let mut node = cell_ui::UiLayoutNode::<FrozenResourceRef>::new("TextInput");
    node.text = "seed".into();
    let node_id = node.id;
    let data = cell_ui::runtime::UiRuntimeData {
        plot_curves: vec![],
        property_bindings: vec![],
        root: node_id,
        nodes: BTreeMap::from([(node_id, node)]),
        stylesheet: String::new(),
        public_slots: BTreeMap::new(),
    };
    let registry = WidgetFactoryRegistry::default();
    let document = super::super::prepared_scene::PreparedUiDocument::from_runtime_data(
        &data,
        1,
        None,
        &registry,
        cell_ui::LayoutBudget::default(),
    )
    .unwrap();
    let input = Arc::new(PreparedRunInput {
        published_content_id: None,
        installation: None,
        library_catalog: Arc::new(Vec::new()),
        function_libraries: Arc::default(),
        sync_functions: Arc::default(),
        frozen: Arc::new(PlayerResourceDirectory {
            project: db::ProjectId::from_raw(raw.project),
            root: key,
            assets: BTreeMap::from([(
                key,
                FrozenRunAsset {
                    key,
                    path: db::AssetPath::new("Main.ui").unwrap(),
                    kind: db::AssetKind::Custom("ui".into()),
                    fingerprint: db::BlobId::for_bytes(b"runtime-ui-gate"),
                    source: Some(source),
                    logical_bytes: 0,
                    audio: None,
                },
            )]),
            floating: BTreeMap::new(),
        }),
        entry: RunEntryKind::Ui,
        entry_policy: RuntimeEntryPolicy::ProjectMain,
        programs: BTreeMap::new(),
        binding_plans: BTreeMap::new(),
        resources: vec![source],
        library_types: vec![],
        scenes: BTreeMap::new(),
        effects: BTreeMap::new(),
        ui_documents: BTreeMap::from([(key, Arc::new(document))]),
        constructor_overrides: BTreeMap::new(),
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        native_helper: None,
        resource_retention: Vec::new(),
    });
    let mut host = RuntimeUiHost::new(
        input.clone(),
        registry,
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        Theme::default(),
    );
    let run = ApplicationRun::start(input, &mut host).unwrap();
    host.arrange(run.root_owner(), Vec2::new(480., 160.))
        .unwrap();
    (host, run, node_id)
}
fn idle(
    host: &mut RuntimeUiHost,
    run: &mut ApplicationRun<PreparedRunInput>,
    collector: &mut input::UiInputCollector,
) -> RuntimeUiFrame {
    let owner = run.root_owner();
    host.update_input_frame(
        run.session_mut(),
        owner,
        Vec2::new(480., 160.),
        &collector.next_frame_with_delta(None, 0.),
    )
    .unwrap()
}
fn request(
    host: &RuntimeUiHost,
    owner: OwnerHandle,
    node: UiNodeId,
    text: &str,
) -> SemanticsActionRequest {
    SemanticsActionRequest {
        target: host.driver(owner).unwrap().widget_for(node).unwrap(),
        action: SemanticsAction::SetValue(text.into()),
    }
}
#[test]
fn pause_retires_queued_ax_and_paste_without_replaying_on_resume() {
    let (mut host, mut run, node) = fixture();
    let owner = run.root_owner();
    let target = host.main_target(owner).unwrap();
    host.focus_leaf(owner, Some(target)).unwrap();
    host.driver_mut(owner).unwrap().focus(node).unwrap();
    let mut collector = input::UiInputCollector::default();
    collector.focus_gained();
    idle(&mut host, &mut run, &mut collector);
    assert!(host.clipboard_context().is_some());
    collector.command(input::UiInputCommand::Paste);
    let frame = idle(&mut host, &mut run, &mut collector);
    let paste = frame
        .frame
        .clipboard_requests
        .iter()
        .find(|r| r.operation == eui::ClipboardOperation::Paste)
        .unwrap()
        .clone();
    // An existing platform acknowledgement must survive retirement of its
    // surrounding input batch. This rejected outcome must never become a retry.
    let report = eui::ClipboardReport {
        id: paste.id,
        operation: Some(eui::ClipboardOperation::Paste),
        status: eui::ClipboardStatus::Rejected(eui::ClipboardRejection::UnknownRequest),
    };
    let mut retained = frame;
    retained.frame.clipboard_reports.push(report.clone());
    host.deferred_frames.push_back((owner, retained));
    assert!(
        host.complete_clipboard(paste.completion(Ok(Some("stale paste".into()))))
            .unwrap()
    );
    host.queue_accessibility_action_after_input(request(&host, owner, node, "stale AX"), 0)
        .unwrap();
    assert_eq!(host.canonical_accessibility_actions.len(), 1);
    assert_eq!(host.canonical_clipboard_completions.len(), 1);
    let lease = host.input_lease(owner).unwrap();
    let focused = host.driver(owner).unwrap().scene().focused_widget();
    let clock = run.observe().active_time;
    run.pause().unwrap();
    host.synchronize_gate(run.observe().state).unwrap();
    assert!(host.canonical_accessibility_actions.is_empty());
    assert!(host.canonical_clipboard_completions.is_empty());
    assert!(host.take_focus_intents().is_empty());
    assert_eq!(host.deferred_frames.len(), 1);
    assert!(host.deferred_frames[0].1.events.is_empty());
    assert!(
        host.deferred_frames[0]
            .1
            .frame
            .clipboard_requests
            .is_empty()
    );
    assert_eq!(
        host.deferred_frames[0].1.frame.clipboard_reports,
        vec![report.clone()]
    );
    assert!(host.clipboard_context().is_none());
    assert_ne!(host.input_lease(owner).unwrap(), lease);
    assert_eq!(
        host.driver(owner).unwrap().scene().focused_widget(),
        focused
    );
    assert_eq!(
        host.queue_accessibility_action_after_input(request(&host, owner, node, "paused AX"), 0),
        Err(RuntimeUiHostError::NotReady)
    );
    assert!(
        !host
            .complete_clipboard(paste.completion(Ok(Some("late paste".into()))))
            .unwrap()
    );
    // Runtime model updates are independent of the user-input gate. Stable
    // paused polling must not retire that new state or its lease repeatedly.
    host.driver_mut(owner)
        .unwrap()
        .set_text(node, "paused runtime value")
        .unwrap();
    let paused = host.input_lease(owner).unwrap();
    for _ in 0..3 {
        host.synchronize_gate(RunState::Paused).unwrap();
    }
    assert_eq!(host.input_lease(owner).unwrap(), paused);
    assert_eq!(
        host.driver(owner).unwrap().get_text(node).unwrap(),
        "paused runtime value"
    );
    run.resume().unwrap();
    host.synchronize_gate(run.observe().state).unwrap();
    let resumed = idle(&mut host, &mut run, &mut collector);
    assert!(resumed.frame.clipboard_reports.contains(&report));
    assert_eq!(
        host.driver(owner).unwrap().get_text(node).unwrap(),
        "paused runtime value"
    );
    assert!(
        !host
            .complete_clipboard(paste.completion(Ok(Some("late after resume".into()))))
            .unwrap()
    );
    host.queue_accessibility_action_after_input(request(&host, owner, node, "fresh AX"), 0)
        .unwrap();
    idle(&mut host, &mut run, &mut collector);
    assert_eq!(
        host.driver(owner).unwrap().get_text(node).unwrap(),
        "fresh AX"
    );
    assert_eq!(run.observe().active_time, clock);
    run.stop(&mut host);
}
