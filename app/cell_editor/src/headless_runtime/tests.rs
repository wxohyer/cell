use super::*;
use cell_project::{
    DesktopProjectStoreProvider, ProjectCommand, ProjectCreateRequest, ProjectEntryRef,
    ProjectLocator, ProjectStoreProvider,
};
fn fixture(kind: db::AssetKind) -> (tempfile::TempDir, ProjectSessionHandle, HeadlessRuntime) {
    let root = std::path::Path::new("/Volumes/App/codex/Cell-editor-cli/c6-prep/host-tests");
    std::fs::create_dir_all(root).unwrap();
    let directory = tempfile::Builder::new()
        .prefix("runtime-")
        .tempdir_in(root)
        .unwrap();
    let session = pollster::block_on(
        DesktopProjectStoreProvider::with_user_state_root(directory.path().join("user"))
            .create_project(ProjectCreateRequest {
                name: "Headless runtime".into(),
                locator: Some(ProjectLocator::DesktopPath(
                    directory.path().join("Runtime.cell"),
                )),
            }),
    )
    .unwrap();
    crate::session_api::configure_product_session(session.as_ref()).unwrap();
    execute(
        &session,
        ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            name: "Main".into(),
            kind: kind.clone(),
        },
    );
    let asset = session
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .find(|asset| asset.kind == kind)
        .unwrap()
        .id;
    execute(
        &session,
        ProjectCommand::SetEntrypoint {
            role: "main".into(),
            asset: Some(asset),
        },
    );
    let runtime = HeadlessRuntime::new(session.clone());
    (directory, session, runtime)
}
fn revision(session: &ProjectSessionHandle) -> ProjectRevision {
    ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation)
}
fn execute(session: &ProjectSessionHandle, command: ProjectCommand) {
    let result = pollster::block_on(session.execute_command_at_revision(
        command,
        "runtime fixture".into(),
        revision(session),
    ))
    .unwrap();
    assert_eq!(
        result.status,
        cell_project::ProjectCommandStatus::Applied,
        "{result:?}"
    );
}
fn finish(runtime: &mut HeadlessRuntime) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while runtime.preparing.is_some() || runtime.tasks.is_pending() {
        // This standalone fixture has no Host frame loop. Wait for the original
        // worker completion instead of hot-spinning old Live authorization reads
        // against its resource session lock. Never retry the original Start.
        if runtime.tasks.is_pending() && !runtime.wake.load(std::sync::atomic::Ordering::Acquire) {
            assert!(
                std::time::Instant::now() < deadline,
                "runtime worker timed out"
            );
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        runtime.service(Duration::ZERO, false);
        assert!(
            std::time::Instant::now() < deadline,
            "runtime preparation timed out"
        );
        std::thread::yield_now();
    }
}
#[test]
fn real_logic_ui_scene_use_zero_time_service_one_driver_and_preserve_author_authority() {
    for kind in [
        db::AssetKind::Blueprint,
        db::AssetKind::Custom("ui".into()),
        db::AssetKind::Scene,
    ] {
        let (_directory, session, mut runtime) = fixture(kind.clone());
        let before = (
            session.current_catalog().unwrap(),
            session.history_state().unwrap(),
            session.author_cursor().unwrap(),
        );
        assert!(runtime.live.is_none());
        let started = runtime
            .control(RuntimeIntent::Start {
                expected_revision: revision(&session),
                debug: false,
            })
            .unwrap();
        assert_eq!(started["runtime_pending"], true);
        assert!(
            runtime.live.is_none(),
            "explicit preparation still has no UiScene/Run until install"
        );
        finish(&mut runtime);
        runtime.outcome.as_ref().unwrap().as_ref().unwrap();
        let run = runtime.live.as_ref().unwrap().run.observe().run;
        for _ in 0..3 {
            runtime.service(Duration::from_secs(60), false);
        }
        assert_eq!(
            runtime.live.as_ref().unwrap().run.observe().active_time,
            Duration::ZERO
        );
        // Pause an active Run before its first normal tick. A finite logic
        // graph may correctly finish on that tick and cannot then be paused.
        runtime.control(RuntimeIntent::Pause { run }).unwrap();
        runtime.service(Duration::from_secs(3), true);
        assert_eq!(
            runtime.live.as_ref().unwrap().run.observe().active_time,
            Duration::ZERO
        );
        runtime.control(RuntimeIntent::Resume { run }).unwrap();
        runtime.service(Duration::from_secs(3), false);
        assert_eq!(
            runtime.live.as_ref().unwrap().run.observe().active_time,
            Duration::ZERO
        );
        runtime.service(Duration::from_millis(20), true);
        assert!(
            runtime.fault.is_none(),
            "{kind:?} original driver fault: {:?}",
            runtime.fault
        );
        let elapsed = runtime.live.as_ref().unwrap().run.observe().active_time;
        assert_eq!(elapsed, Duration::from_millis(20));
        let observed = runtime
            .control(RuntimeIntent::Observe { run: Some(run) })
            .unwrap();
        assert_eq!(observed["capabilities"]["gpu_presentation"], false);
        assert_eq!(
            runtime.live.as_ref().unwrap().run.observe().active_time,
            elapsed
        );
        assert_eq!(
            (
                session.current_catalog().unwrap(),
                session.history_state().unwrap(),
                session.author_cursor().unwrap()
            ),
            before
        );
        runtime.control(RuntimeIntent::Stop { run }).unwrap();
        runtime.request_close();
        runtime.service(Duration::ZERO, false);
        assert!(runtime.is_drained());
        assert_eq!(
            runtime.live.as_ref().unwrap().run.observe().state,
            cell_runtime::RunState::Stopped
        );
    }
}
#[test]
fn source_change_after_original_prepare_rejects_original_input_without_loading_latest() {
    let (_directory, session, mut runtime) = fixture(db::AssetKind::Blueprint);
    let started = runtime
        .control(RuntimeIntent::Start {
            expected_revision: revision(&session),
            debug: false,
        })
        .unwrap();
    let original = runtime.preparing.as_ref().unwrap().revision;
    execute(
        &session,
        ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            name: "Accepted after prepare".into(),
        },
    );
    let accepted = (
        session.current_catalog().unwrap(),
        session.history_state().unwrap(),
        session.author_cursor().unwrap(),
    );
    finish(&mut runtime);
    assert!(runtime.outcome.as_ref().unwrap().is_err());
    assert!(runtime.live.is_none());
    assert_ne!(revision(&session), original);
    assert!(
        runtime
            .handle(ViewIntent::RuntimePoll {
                sequence: started["sequence"].as_u64().unwrap()
            })
            .is_err()
    );
    assert_eq!(
        (
            session.current_catalog().unwrap(),
            session.history_state().unwrap(),
            session.author_cursor().unwrap()
        ),
        accepted
    );
}
#[test]
fn cancel_keeps_original_preparation_until_completion_and_close_drains_it() {
    let (_directory, session, mut runtime) = fixture(db::AssetKind::Blueprint);
    let started = runtime
        .control(RuntimeIntent::Start {
            expected_revision: revision(&session),
            debug: false,
        })
        .unwrap();
    let sequence = started["sequence"].as_u64().unwrap();
    runtime
        .control(RuntimeIntent::CancelStart { sequence })
        .unwrap();
    assert!(
        runtime.preparing.is_some(),
        "cancellation cannot drop the original future"
    );
    assert!(!runtime.is_drained());
    runtime.request_close();
    finish(&mut runtime);
    assert!(runtime.live.is_none());
    assert!(runtime.outcome.as_ref().unwrap().is_err());
    assert!(runtime.is_drained());
}

#[test]
fn actual_player_fault_retains_typed_stage_and_complete_partial_tick_evidence() {
    let (_directory, session, mut runtime) = fixture(db::AssetKind::Blueprint);
    let original = (
        session.current_catalog().unwrap(),
        session.history_state().unwrap(),
        session.author_cursor().unwrap(),
    );
    runtime
        .control(RuntimeIntent::Start {
            expected_revision: revision(&session),
            debug: false,
        })
        .unwrap();
    finish(&mut runtime);
    let live = runtime.live.as_mut().unwrap();
    let error = live
        .run
        .drive_frame(
            &mut live.host.core,
            Duration::from_secs(1),
            Default::default(),
            None,
        )
        .unwrap_err();
    assert_eq!(error.stage, cell_player::driver::AdvanceStage::Budget);
    let evidence = advance_error_value(error);
    assert_eq!(evidence["stage"], "budget");
    assert_eq!(evidence["tick_attempted"], false);
    assert!(evidence["partial_tick"].is_null());
    assert_eq!(live.run.observe().state, cell_runtime::RunState::Stopped);
    let partial = advance_error_value(cell_player::driver::AdvanceError {
        stage: cell_player::driver::AdvanceStage::Installation,
        message: "original completed VM slice followed by install failure".into(),
        tick_attempted: true,
        partial_tick: Some(cell_runtime::TickReport {
            steps: 11,
            dispatched_events: 2,
            completed: 3,
            yielded: 4,
            faults: 5,
        }),
    });
    assert_eq!(
        partial["partial_tick"],
        json!({"steps":11,"dispatched_events":2,"completed":3,"yielded":4,"faults":5})
    );
    assert_eq!(
        (
            session.current_catalog().unwrap(),
            session.history_state().unwrap(),
            session.author_cursor().unwrap()
        ),
        original
    );
}

#[test]
fn one_reviewed_print_preserves_screen_console_order_and_never_reappends_on_observe() {
    use blueprint_editor::{BlueprintNodeRegistry, GraphTarget, NodeTemplate};
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::{
        ProjectAuthorDocument, ProjectAuthorDocumentRequest, ProjectSessionEditStatus,
    };
    use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRef, SemanticValue};
    use std::collections::BTreeMap;

    fn name(value: &str) -> SemanticName {
        value.parse().unwrap()
    }
    fn read(session: &ProjectSessionHandle, asset: db::AssetId) -> ProjectAuthorDocument {
        pollster::block_on(session.read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: revision(session),
                max_bytes: cell_project::IMPORT_DESCRIPTOR_BYTES as u64,
            },
            OperationContext::default(),
        ))
        .unwrap()
    }
    fn action(
        session: &ProjectSessionHandle,
        asset: db::AssetId,
        target: SemanticRef,
        operation: &str,
        arguments: BTreeMap<SemanticName, SemanticValue>,
    ) {
        let source = read(session, asset);
        let cursor = session.edit_cursor().unwrap();
        let published = revision(session);
        let before = (
            session.current_catalog().unwrap(),
            session.history_state().unwrap(),
            session.author_cursor().unwrap(),
        );
        let plan = pollster::block_on(session.prepare_session_edit(
            SystemIdGenerator.generate(),
            ProjectCommand::ApplySemanticAction {
                asset,
                request: SemanticActionRequest {
                    request_id: SystemIdGenerator.generate(),
                    target,
                    operation: name(operation),
                    arguments,
                    expected_revision: Some(source.document.revision),
                    dry_run: false,
                },
            },
            "reviewed single dual-channel PrintString".into(),
            published,
            cursor,
        ))
        .unwrap();
        let changes = plan.preview().changes.clone();
        assert!(!changes.is_empty());
        assert_eq!(
            (
                session.current_catalog().unwrap(),
                session.history_state().unwrap(),
                session.author_cursor().unwrap(),
            ),
            before,
            "review must not edit author authority"
        );
        let accepted = pollster::block_on(session.apply_prepared_session_edit(plan)).unwrap();
        assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(accepted.published_revision, published);
        assert_eq!(accepted.from, cursor);
        assert_eq!(accepted.to.session, cursor.session);
        assert_eq!(accepted.to.seq, cursor.seq + 1);
        assert_eq!(accepted.history.undo_len, before.1.undo_len + 1);
        assert_eq!(accepted.changes, changes);
    }

    let (_directory, session, mut runtime) = fixture(db::AssetKind::Blueprint);
    let asset = session
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .find(|asset| asset.kind == db::AssetKind::Blueprint)
        .unwrap()
        .id;
    let source = read(&session, asset);
    let document = blueprint_editor::decode_program(&source.document.bytes).unwrap();
    let definition = document.attachment.inline_definition().unwrap();
    let handler = definition
        .handlers
        .iter()
        .find(|handler| handler.host_event == "blueprint.ready")
        .unwrap()
        .clone();
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph: handler.graph,
    };
    action(
        &session,
        asset,
        blueprint_editor::graph_semantic_ref(asset.into_raw(), target),
        "blueprint.node_create",
        BTreeMap::from([
            (
                name("blueprint.node_kind"),
                SemanticValue::Text(
                    BlueprintNodeRegistry::new()
                        .definition(NodeTemplate::PrintString)
                        .kind
                        .to_string(),
                ),
            ),
            (name("blueprint.position_x"), SemanticValue::Number(240.)),
            (name("blueprint.position_y"), SemanticValue::Number(120.)),
        ]),
    );
    let source = read(&session, asset);
    let document = blueprint_editor::decode_program(&source.document.bytes).unwrap();
    let definition = document.attachment.inline_definition().unwrap();
    let graph = definition.graph(handler.graph).unwrap();
    let prints: Vec<_> = graph
        .nodes
        .iter()
        .filter(|node| node.template == NodeTemplate::PrintString)
        .collect();
    assert_eq!(prints.len(), 1, "the formal graph has exactly one print");
    let print = prints[0];
    let blueprint_editor::NodeProperty::PrintString(settings) = &print.property else {
        panic!("PrintString template lost its original settings");
    };
    assert!(settings.print_to_screen && settings.print_to_log);
    let print_id = print.id;
    let pin = |node_id, key: &str| {
        let node = graph.nodes.iter().find(|node| node.id == node_id).unwrap();
        let index = (0..node.pin_count())
            .find(|index| node.pin(*index).is_some_and(|pin| pin.id.as_ref() == key))
            .unwrap();
        node.pins[index]
    };
    let from = blueprint_editor::pin_semantic_ref(
        asset.into_raw(),
        target,
        handler.entry,
        pin(handler.entry, "then"),
    );
    let to = blueprint_editor::pin_semantic_ref(
        asset.into_raw(),
        target,
        print_id,
        pin(print_id, "exec"),
    );
    action(
        &session,
        asset,
        blueprint_editor::node_semantic_ref(asset.into_raw(), target, print_id),
        "blueprint.property_set",
        BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.text".into()),
            ),
            (
                name("blueprint.property_value"),
                SemanticValue::Text("ONE_DUAL_CHANNEL_PRINT".into()),
            ),
        ]),
    );
    action(
        &session,
        asset,
        from,
        "blueprint.pin_connect",
        BTreeMap::from([(
            name("blueprint.target_pin"),
            SemanticValue::Reference(Box::new(to)),
        )]),
    );
    let original = (
        session.current_catalog().unwrap(),
        session.history_state().unwrap(),
        session.author_cursor().unwrap(),
        read(&session, asset),
    );
    runtime
        .control(RuntimeIntent::Start {
            expected_revision: revision(&session),
            debug: false,
        })
        .unwrap();
    finish(&mut runtime);
    runtime.outcome.as_ref().unwrap().as_ref().unwrap();
    let run = runtime.live.as_ref().unwrap().run.observe().run;
    assert!(
        runtime.output.is_empty(),
        "zero-time installation is not a normal tick"
    );
    runtime.service(Duration::from_millis(20), true);
    assert!(runtime.fault.is_none(), "{:?}", runtime.fault);
    let observed = runtime
        .control(RuntimeIntent::Observe { run: Some(run) })
        .unwrap();
    let expected = json!([
        {"asset":asset,"message":"ONE_DUAL_CHANNEL_PRINT","channel":"screen"},
        {"asset":asset,"message":"ONE_DUAL_CHANNEL_PRINT","channel":"console"}
    ]);
    assert_eq!(observed["output"], expected);
    assert_eq!(observed["output_dropped"], 0);
    let window = observed["output_window"].clone();
    assert_eq!(window["schema_id"], "cell.run_output_window");
    assert_eq!(window["schema_version"], 1);
    assert_eq!(window["run"], json!(run));
    assert_eq!(window["first_sequence"], 0);
    assert_eq!(window["next_sequence"], 2);
    assert_eq!(window["dropped"], 0);
    assert_eq!(window["saturated"], false);
    assert_eq!(window["records"].as_array().unwrap().len(), 2);
    for (index, channel) in ["screen", "console"].into_iter().enumerate() {
        let record = &window["records"][index];
        assert_eq!(record["sequence"], index);
        assert_eq!(record["channel"], channel);
        assert_eq!(record["text"], "ONE_DUAL_CHANNEL_PRINT");
        assert_eq!(record["scope"]["run"], json!(run));
        assert_eq!(record["source"]["asset"], json!(asset));
        assert!(!record["call"].is_null());
    }
    let frozen = observed["frozen_source"].clone();
    assert_eq!(frozen["project"], json!(session.manifest().project_id));
    assert_eq!(frozen["author_cursor"], json!(original.2));
    assert!(!frozen["fingerprint"].is_null());
    let time = runtime.live.as_ref().unwrap().run.observe().active_time;
    for _ in 0..3 {
        // A direct observation performs authorization/model reads only. Server
        // scheduling is separate and is not smuggled into the observer API.
        let cached = runtime
            .control(RuntimeIntent::Observe { run: Some(run) })
            .unwrap();
        assert_eq!(cached["output_window"], window);
        assert_eq!(
            runtime.live.as_ref().unwrap().run.observe().active_time,
            time
        );
    }
    for _ in 0..3 {
        runtime.service(Duration::ZERO, false);
        runtime.service(Duration::from_millis(20), true);
        let next = runtime
            .control(RuntimeIntent::Observe { run: Some(run) })
            .unwrap();
        assert_eq!(
            next["output"], expected,
            "the original messages must not be reappended"
        );
        assert_eq!(next["output_dropped"], 0);
        assert_eq!(
            next["output_window"], window,
            "a cumulative read must retain the exact cursor and epoch"
        );
    }
    assert_eq!(
        (
            session.current_catalog().unwrap(),
            session.history_state().unwrap(),
            session.author_cursor().unwrap(),
            read(&session, asset),
        ),
        original,
        "runtime output cannot edit author authority"
    );
    // Source staleness is independent of the original Run's control authority.
    action(
        &session,
        asset,
        blueprint_editor::node_semantic_ref(asset.into_raw(), target, print_id),
        "blueprint.property_set",
        BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.key".into()),
            ),
            (
                name("blueprint.property_value"),
                SemanticValue::Text("SOURCE_CHANGED_AFTER_FROZEN_RUN".into()),
            ),
        ]),
    );
    let after_author_change = (
        session.current_catalog().unwrap(),
        session.history_state().unwrap(),
        session.author_cursor().unwrap(),
        read(&session, asset),
    );
    assert_eq!(json!(revision(&session)), frozen["published_revision"]);
    assert_ne!(
        after_author_change.2, original.2,
        "accepted author edit advances only its author cursor"
    );
    runtime.service(Duration::ZERO, false);
    let stale = runtime
        .control(RuntimeIntent::Observe { run: Some(run) })
        .unwrap();
    assert_eq!(stale["source_stale"], true);
    assert_eq!(
        stale["frozen_source"], frozen,
        "a stale Run never swaps in current author data"
    );
    assert_eq!(stale["output_window"], window);
    let stopped = runtime.control(RuntimeIntent::Stop { run }).unwrap();
    assert_eq!(stopped["state"], "stopped");
    assert_eq!(
        stopped["output_window"], window,
        "Stop retains the original bounded evidence"
    );

    // Merely accepting a replacement preparation, or its later cancellation,
    // cannot relabel or clear the old installed Run's output window.
    let preparation = runtime
        .control(RuntimeIntent::Start {
            expected_revision: revision(&session),
            debug: false,
        })
        .unwrap();
    assert_eq!(runtime.observation().unwrap()["output_window"], window);
    runtime
        .control(RuntimeIntent::CancelStart {
            sequence: preparation["sequence"].as_u64().unwrap(),
        })
        .unwrap();
    finish(&mut runtime);
    assert!(runtime.outcome.as_ref().unwrap().is_err());
    assert_eq!(runtime.observation().unwrap()["output_window"], window);

    runtime
        .control(RuntimeIntent::Start {
            expected_revision: revision(&session),
            debug: false,
        })
        .unwrap();
    finish(&mut runtime);
    runtime.outcome.as_ref().unwrap().as_ref().unwrap();
    let new_run = runtime.live.as_ref().unwrap().run.observe().run;
    assert_ne!(new_run, run);
    let empty = runtime
        .control(RuntimeIntent::Observe { run: Some(new_run) })
        .unwrap();
    assert_ne!(empty["output_window"]["epoch"], window["epoch"]);
    assert_eq!(empty["output_window"]["run"], json!(new_run));
    assert_eq!(empty["output_window"]["next_sequence"], 0);
    assert!(
        empty["output_window"]["records"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        runtime
            .control(RuntimeIntent::Observe { run: Some(run) })
            .unwrap_err()
            .code,
        "stale_run"
    );
    let live = runtime.live.as_mut().unwrap();
    let instance = live.run.root_instance().unwrap();
    let sequences = live
        .run
        .session_mut()
        .emit_host_event(instance, "blueprint.ready", None, BTreeMap::new())
        .unwrap();
    assert_eq!(
        sequences.len(),
        1,
        "a second real Host event, not a synthetic output record"
    );
    runtime.service(Duration::from_millis(20), true);
    let repeated = runtime
        .control(RuntimeIntent::Observe { run: Some(new_run) })
        .unwrap();
    let records = repeated["output_window"]["records"].as_array().unwrap();
    assert_eq!(
        records.len(),
        4,
        "two real invocations each emit Screen then Console"
    );
    assert_eq!(repeated["output_window"]["next_sequence"], 4);
    for (index, record) in records.iter().enumerate() {
        assert_eq!(record["sequence"], index);
        assert_eq!(
            record["channel"],
            if index % 2 == 0 { "screen" } else { "console" }
        );
        assert_eq!(record["text"], "ONE_DUAL_CHANNEL_PRINT");
        assert_eq!(record["scope"]["run"], json!(new_run));
    }
    assert_ne!(
        records[0]["scope"]["invocation"], records[2]["scope"]["invocation"],
        "same text from distinct invocations must not be deduplicated"
    );
    let repeated_window = repeated["output_window"].clone();
    runtime
        .control(RuntimeIntent::Stop { run: new_run })
        .unwrap();
    assert_eq!(
        runtime.observation().unwrap()["output_window"],
        repeated_window
    );
    assert_eq!(
        (
            session.current_catalog().unwrap(),
            session.history_state().unwrap(),
            session.author_cursor().unwrap(),
            read(&session, asset)
        ),
        after_author_change
    );
    runtime.request_close();
    runtime.service(Duration::ZERO, false);
    assert!(runtime.is_drained());
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn original_frozen_start_conflict_is_terminal_in_real_engine_and_suffix_saves_reopens() {
    use crate::automation::{
        Automation, Envelope, HostKind, Instance, Request,
        protocol::{PROTOCOL_VERSION, REQUEST_SCHEMA_ID},
        transport::{AutomationTransport, InProcessClient, InProcessTransport, Incoming},
    };
    use crate::headless::HeadlessHost;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::{ProjectAccessMode, ProjectSessionEditStatus};

    struct Transport {
        inner: InProcessTransport,
        instance: Instance,
    }
    impl AutomationTransport for Transport {
        fn instance(&self) -> &Instance {
            &self.instance
        }
        fn try_recv(&mut self) -> Result<Incoming, std::sync::mpsc::TryRecvError> {
            self.inner.try_recv()
        }
        fn set_accepting_requests(&mut self, accepting: bool) {
            self.inner.set_accepting_requests(accepting);
        }
        fn has_pending_requests(&self) -> bool {
            self.inner.has_pending_requests()
        }
    }
    fn send(
        host: &mut HeadlessHost,
        client: &InProcessClient,
        grant: Option<&str>,
        request: Request,
    ) -> Value {
        let response = client
            .enqueue(Envelope {
                schema_id: REQUEST_SCHEMA_ID.into(),
                version: PROTOCOL_VERSION,
                request_id: uuid::Uuid::new_v4().to_string(),
                instance: host.instance().instance.clone(),
                grant: grant.map(str::to_owned),
                request,
            })
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            host.tick().unwrap();
            if let Ok(reply) = response.try_recv() {
                return reply.unwrap();
            }
            assert!(
                std::time::Instant::now() < deadline,
                "engine response timed out"
            );
            std::thread::yield_now();
        }
    }

    let (directory, session, runtime) = fixture(db::AssetKind::Blueprint);
    let path = directory.path().join("Runtime.cell");
    let (transport, client) = InProcessTransport::new(Arc::new(|| {}));
    let mut host = HeadlessHost::bind(
        DesktopProjectStoreProvider::with_user_state_root(directory.path().join("user")),
        session.clone(),
        path.clone(),
        |project| {
            let mut instance = transport.instance().clone();
            instance.host_kind = HostKind::HeadlessSession;
            instance.project = Some(project);
            instance.writable = Some(true);
            Automation::with_transport(
                Transport {
                    inner: transport,
                    instance,
                },
                Arc::new(|| {}),
            )
        },
    )
    .unwrap();
    host.runtime = Some(runtime);
    let grant = send(&mut host, &client, None, Request::Attach)["grant"]
        .as_str()
        .unwrap()
        .to_owned();
    let published = revision(&session);
    let started = send(
        &mut host,
        &client,
        Some(&grant),
        Request::Runtime {
            intent: RuntimeIntent::Start {
                expected_revision: published,
                debug: false,
            },
        },
    );
    let operation = started["operation"].as_str().unwrap().to_owned();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while host.runtime.as_ref().unwrap().preparing.is_none() {
        host.tick().unwrap();
        assert!(
            std::time::Instant::now() < deadline,
            "original Start was not handed off"
        );
        std::thread::yield_now();
    }
    // Consume the ORIGINAL factory future once, before invoking its install
    // boundary. This deterministically exposes the real freeze/install gap;
    // the result is not a rebuilt input, injected error or fabricated receipt.
    let runtime = host.runtime.as_mut().unwrap();
    let prepared = loop {
        if let Some(result) = runtime.tasks.poll() {
            break result.unwrap().unwrap();
        }
        assert!(
            std::time::Instant::now() < deadline,
            "actual source factory timed out"
        );
        std::thread::yield_now();
    };
    let original_cursor = runtime.preparing.as_ref().unwrap().cursor.unwrap();
    assert_eq!(prepared.frozen.author_cursor, Some(original_cursor));
    runtime.preparing.as_mut().unwrap().result = Some(prepared);
    assert!(runtime.live.is_none());
    assert_eq!(runtime.sequence, 1, "exactly one original Start");

    let original_history = session.history_state().unwrap();
    let plan = pollster::block_on(session.prepare_session_edit(
        SystemIdGenerator.generate(),
        ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            name: "Accepted after original freeze".into(),
        },
        "retain one accepted author suffix".into(),
        published,
        original_cursor,
    ))
    .unwrap();
    assert_eq!(session.edit_cursor().unwrap(), original_cursor);
    assert_eq!(session.history_state().unwrap(), original_history);
    let accepted = pollster::block_on(session.apply_prepared_session_edit(plan)).unwrap();
    assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(accepted.from, original_cursor);
    assert_eq!(accepted.to.seq, original_cursor.seq + 1);
    assert_eq!(accepted.history.undo_len, original_history.undo_len + 1);
    host.recovery
        .accepted(session.manifest().project_id, session.clone(), &accepted);
    let suffix_catalog = session.current_catalog().unwrap();
    let suffix_history = session.history_state().unwrap();

    host.tick().unwrap();
    let runtime = host.runtime.as_ref().unwrap();
    assert!(runtime.preparing.is_none() && runtime.live.is_none());
    assert_eq!(runtime.sequence, 1);
    let original_error = runtime.outcome.as_ref().unwrap().as_ref().unwrap_err();
    assert_eq!(original_error.code, "revision_conflict");
    assert_eq!(original_error.message, "original prepared source changed");
    let failed = send(
        &mut host,
        &client,
        Some(&grant),
        Request::Operation {
            operation: operation.clone(),
        },
    );
    assert_eq!(failed["receipt"]["state"], "failed", "{failed}");
    assert_eq!(failed["receipt"]["error"]["code"], "run_start_failed");
    let message = failed["receipt"]["error"]["message"].as_str().unwrap();
    assert!(
        message.contains("revision_conflict")
            && message.contains("original prepared source changed")
    );
    for _ in 0..3 {
        host.tick().unwrap();
        let repeated = send(
            &mut host,
            &client,
            Some(&grant),
            Request::Operation {
                operation: operation.clone(),
            },
        );
        assert_eq!(
            repeated, failed,
            "original terminal receipt cannot revive or replay"
        );
        assert_eq!(host.runtime.as_ref().unwrap().sequence, 1);
    }
    send(
        &mut host,
        &client,
        Some(&grant),
        Request::OperationAck { operation },
    );
    assert_eq!(session.current_catalog().unwrap(), suffix_catalog);
    assert_eq!(session.history_state().unwrap(), suffix_history);
    assert_eq!(session.edit_cursor().unwrap(), accepted.to);

    let save = pollster::block_on(session.prepare_session_save(
        SystemIdGenerator.generate(),
        None,
        "explicitly save the accepted suffix after failed original Start".into(),
        published,
        accepted.to,
    ))
    .unwrap();
    let saved = pollster::block_on(session.apply_prepared_session_save(save)).unwrap();
    assert_eq!(
        saved.command.status,
        cell_project::ProjectCommandStatus::Applied
    );
    assert_eq!(saved.saved_through, accepted.to);
    host.recovery
        .published(session.manifest().project_id, &session, saved.saved_through);
    let saved_catalog = session.current_catalog().unwrap();
    assert_eq!(session.history_state().unwrap(), suffix_history);
    host.request_close();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        host.tick().unwrap();
        if host.try_close().unwrap() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "failed original Start blocked close"
        );
        std::thread::yield_now();
    }
    assert!(
        host.automation.close_is_drained(),
        "original pending Start was retired"
    );
    assert!(host.runtime.as_ref().unwrap().is_drained());
    drop(host);
    drop(session);
    let provider = DesktopProjectStoreProvider::with_user_state_root(directory.path().join("user"));
    let reopened = pollster::block_on(provider.open_project(
        ProjectLocator::DesktopPath(path),
        ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    assert_eq!(reopened.current_catalog().unwrap(), saved_catalog);
    assert_eq!(
        ProjectRevision::new(reopened.current_explorer_snapshot().unwrap().generation),
        saved.command.revision
    );
}

#[cfg(unix)]
#[test]
fn real_missing_helper_task_reports_original_typed_diagnostic_without_private_payloads() {
    use blueprint_editor::author_commands::{BlueprintAuthorPlan, BlueprintEditKind};
    use blueprint_editor::{BlueprintEditor, GraphTarget, NodeTemplate};
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::ProjectAuthorDocumentRequest;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn author(
        session: &ProjectSessionHandle,
        asset: db::AssetId,
    ) -> cell_project::ProjectAuthorDocument {
        pollster::block_on(session.read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: revision(session),
                max_bytes: cell_project::IMPORT_DESCRIPTOR_BYTES as u64,
            },
            OperationContext::default(),
        ))
        .unwrap()
    }
    fn edit(session: &ProjectSessionHandle, asset: db::AssetId, kind: BlueprintEditKind) {
        let source = author(session, asset);
        let program = blueprint_editor::decode_program(&source.document.bytes).unwrap();
        let definition = program.attachment.inline_definition().unwrap();
        let graph = definition.graph(program.main_graph).unwrap();
        let editor = BlueprintEditor::from_graph_data(graph).unwrap();
        let plan = BlueprintAuthorPlan::from_kind_for_graph(
            asset,
            GraphTarget::Definition {
                definition: definition.id,
                graph: program.main_graph,
            },
            &editor,
            kind,
        )
        .unwrap()
        .unwrap();
        execute(
            session,
            ProjectCommand::ApplySemanticAction {
                asset,
                request: cell_semantics::SemanticActionRequest {
                    request_id: SystemIdGenerator.generate(),
                    target: plan.target,
                    operation: plan.operation.parse().unwrap(),
                    arguments: plan.arguments,
                    expected_revision: Some(source.document.revision),
                    dry_run: false,
                },
            },
        );
    }
    pollster::block_on(async {
        let (directory, session, mut runtime) = fixture(db::AssetKind::Blueprint);
        let project = session.manifest().project_id;
        let asset = session
            .current_catalog()
            .unwrap()
            .assets
            .values()
            .find(|asset| asset.kind == db::AssetKind::Blueprint)
            .unwrap()
            .id;
        let imported = blueprint_editor::prepare_function_package_import(
            session.as_ref(),
            include_bytes!(
                "../../../../blueprint_function_wasm/fixtures/function-library-probe.cellfn"
            ),
            ProjectEntryRef::Project { id: project },
            db::AssetPath::new("Probe.cellfunclib").unwrap(),
            "Probe".into(),
            revision(&session),
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert_eq!(
            session
                .apply_prepared(imported.prepared)
                .await
                .unwrap()
                .status,
            cell_project::ProjectCommandStatus::Applied
        );
        let catalog = crate::function_library_catalog::read_project_function_catalog(
            session.as_ref(),
            project,
            revision(&session),
            OperationContext::default(),
        )
        .await
        .unwrap();
        let (entry, digest) = catalog
            .iter()
            .find_map(|package| {
                package
                    .entries
                    .iter()
                    .find(|entry| entry.reference.identity.function_id == "lerp")
                    .map(|entry| (entry.clone(), package.descriptor.package_digest.clone()))
            })
            .unwrap();
        let namespace = entry.library.namespace;
        edit(
            &session,
            asset,
            BlueprintEditKind::CreateLibraryCall {
                entry,
                position: math::Vec2::new(200., 100.),
            },
        );
        edit(
            &session,
            asset,
            BlueprintEditKind::Create {
                template: NodeTemplate::PrintString,
                position: math::Vec2::new(400., 100.),
            },
        );
        let source = author(&session, asset);
        let program = blueprint_editor::decode_program(&source.document.bytes).unwrap();
        let definition = program.attachment.inline_definition().unwrap();
        let graph = definition.graph(program.main_graph).unwrap();
        let editor = BlueprintEditor::from_graph_data(graph).unwrap();
        let start = editor
            .nodes
            .iter()
            .find(|node| node.template == NodeTemplate::BeginPlay)
            .unwrap();
        let call = editor
            .nodes
            .iter()
            .find(|node| node.template == NodeTemplate::LibraryCall)
            .unwrap();
        let print = editor
            .nodes
            .iter()
            .find(|node| node.template == NodeTemplate::PrintString)
            .unwrap();
        let pin = |node: &blueprint_editor::BlueprintNode, key: &str| {
            (0..node.pin_count())
                .find(|index| node.pin(*index).is_some_and(|pin| pin.id.as_ref() == key))
                .and_then(|index| node.pin_id(index))
                .unwrap()
        };
        for (from, from_key, to) in [(start, "then", call), (call, "completed", print)] {
            edit(
                &session,
                asset,
                BlueprintEditKind::Connect {
                    from_node: from.id,
                    from_pin: pin(from, from_key),
                    to_node: to.id,
                    to_pin: pin(to, "exec"),
                },
            );
        }
        for (key, value) in [("a", 0.), ("b", 1.), ("t", 0.5)] {
            let port = blueprint_editor::function_library::derive_port_id(
                namespace,
                "lerp",
                blueprint_editor::function_library::CallablePortRole::Input,
                key,
            )
            .unwrap();
            edit(
                &session,
                asset,
                BlueprintEditKind::SetProperty {
                    node: call.id,
                    name: "blueprint.library_input".into(),
                    value: blueprint_editor::function_library::override_value(
                        port,
                        cell_semantics::SemanticValue::Number(value),
                    ),
                },
            );
        }
        let before = (
            session.current_catalog().unwrap(),
            session.history_state().unwrap(),
            session.author_cursor().unwrap(),
            author(&session, asset),
        );
        // Explicit original approval is independent of importing or reading the
        // package. The actual task must reach the trusted helper policy below.
        runtime.approvals.approve(project, &digest).unwrap();
        let input = author_run_service::prepare_source(
            session.as_ref(),
            AuthorRunRequest {
                project,
                revision: revision(&session),
                author_cursor: session.author_cursor().unwrap(),
                policy: RunReadPolicy::ConfirmedAuthor,
                entry: AuthorRunEntry::Main,
                limits: RunInputLimits::default(),
            },
            &runtime.approvals.for_project(project),
            None,
            OperationContext::default(),
        )
        .await
        .unwrap();
        let registry = author_run_service::runtime_registry().unwrap();
        let mut player = author_run_service::prepare_player(&input, &registry).unwrap();
        let executable = directory
            .path()
            .join("private_helper_path_canary/bin/editor");
        std::fs::create_dir_all(executable.parent().unwrap()).unwrap();
        let provider_calls = Arc::new(AtomicUsize::new(0));
        let count = provider_calls.clone();
        // Test composition supplies a real trusted policy over a missing fixed
        // layout, not a fabricated LibraryCallError or replacement VM behavior.
        Arc::get_mut(&mut player).unwrap().native_helper = Some(Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
            cell_player::platform::helper::plan_at(
                &executable,
                Some(&"00".repeat(32)),
                cell_player::platform::helper::POLICY_VERSION,
            )
        }));
        let player_ui = cell_player::ui::host::RuntimeUiHost::new(
            player.clone(),
            registry,
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            eui::Theme::default(),
        );
        let app_ui = crate::runtime_ui_host::RuntimeUiHost::new(
            input.clone(),
            author_run_service::runtime_registry().unwrap(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            eui::Theme::default(),
        );
        let mut host = ApplicationRuntimeHost::new(input.clone(), app_ui).unwrap();
        // Only the pre-Run platform provider differs. All compiled source,
        // approved implementations and actual Player/VM behavior are original.
        host.core =
            cell_player::application_runtime_host::ApplicationRuntimeHost::new(player, player_ui)
                .unwrap();
        let helper_before = host.native_helper_drain_state();
        let run = ApplicationRun::start(input, &mut host).unwrap();
        let run_id = run.observe().run;
        let output_window = crate::run_observation::RunOutputWindow::new(run_id);
        runtime.live = Some(Live {
            run,
            host,
            output_window,
        });
        runtime.service(Duration::from_millis(20), true);
        assert_eq!(
            provider_calls.load(Ordering::SeqCst),
            1,
            "the actual task reached the trusted missing-helper policy once"
        );
        let original = runtime.live.as_ref().unwrap().run.observe();
        assert_eq!(original.state, cell_runtime::RunState::Completed);
        assert_eq!(original.tasks, 0);
        assert_eq!(
            original.faulted_instances, 0,
            "one nonfatal invocation does not exhaust the original instance threshold"
        );
        assert_eq!(original.diagnostics_total, 1);
        assert_eq!(original.diagnostics.len(), 1);
        let error = &original.diagnostics[0];
        assert_eq!(error.kind, cell_runtime::RuntimeErrorKind::Host);
        let library = error.library_error.as_ref().unwrap();
        assert_eq!(library.kind, blueprint::LibraryCallErrorKind::Unavailable);
        assert_eq!(library.code, "cell.library.helper_manifest");
        let scope = error.scope.as_deref().copied().unwrap();
        scope.validate().unwrap();
        assert_eq!(scope.run, run_id);
        let location = error.source.as_deref().unwrap();
        assert_eq!(location.owner.project, project.into_raw());
        assert_eq!(location.owner.resource, asset.into_raw());
        assert_eq!(location.owner.definition, definition.id);
        assert_eq!(location.graph, program.main_graph);
        assert_eq!(location.node, Some(call.id));
        assert_eq!(
            runtime
                .live
                .as_ref()
                .unwrap()
                .host
                .native_helper_drain_state(),
            helper_before,
            "a rejected helper policy cannot initialize/replace the original supervisor or launch a child"
        );
        let expected = json!([{
            "kind":"host", "message_redacted":true,
            "scope":crate::automation::debug_protocol::DebugScope::from(scope),
            "source":crate::automation::DebugSource::from(location.clone()),
            "library_error":{
                "kind":"unavailable", "code":"cell.library.helper_manifest",
                "message_redacted":true, "field_redacted":true,
                "source":library.source.clone().map(crate::automation::DebugSource::from)
            }
        }]);
        for _ in 0..3 {
            let observed = runtime
                .control(RuntimeIntent::Observe { run: Some(run_id) })
                .unwrap();
            assert_eq!(observed["state"], "completed");
            assert!(observed["fault"].is_null());
            assert_eq!(
                observed["output"],
                json!([]),
                "downstream Print must not run after the failed Task"
            );
            assert_eq!(observed["diagnostics_total"], 1);
            assert_eq!(observed["diagnostics"], expected);
            let wire = observed["diagnostics"].to_string();
            assert!(!wire.contains("private_helper_path_canary"));
            assert!(!wire.contains(&library.message));
            assert!(observed["diagnostics"][0].get("message").is_none());
            assert!(
                observed["diagnostics"][0]["library_error"]
                    .get("message")
                    .is_none()
            );
            assert!(
                observed["diagnostics"][0]["library_error"]
                    .get("field")
                    .is_none()
            );
            assert!(
                observed["diagnostics"][0]["library_error"]
                    .get("reference")
                    .is_none()
            );
            let public_scope: crate::automation::debug_protocol::DebugScope =
                serde_json::from_value(observed["diagnostics"][0]["scope"].clone()).unwrap();
            assert_eq!(blueprint::InvocationScope::from(public_scope), scope);
            let public_source: crate::automation::DebugSource =
                serde_json::from_value(observed["diagnostics"][0]["source"].clone()).unwrap();
            assert_eq!(blueprint::SourceLocation::from(public_source), *location);
            runtime.service(Duration::ZERO, false);
        }
        assert_eq!(
            (
                session.current_catalog().unwrap(),
                session.history_state().unwrap(),
                session.author_cursor().unwrap(),
                author(&session, asset)
            ),
            before
        );
        runtime
            .control(RuntimeIntent::Stop { run: run_id })
            .unwrap();
        runtime.request_close();
        runtime.service(Duration::ZERO, false);
        assert!(runtime.is_drained());
    });
}
