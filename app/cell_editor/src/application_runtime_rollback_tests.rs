//! Runtime candidates must retire silently before publication; author bytes stay frozen.
use crate::{
    application_run::prepare_runtime_instance,
    application_runtime_host::ApplicationRuntimeHost,
    frozen_scene_input::PreparedSceneRuntimeInput,
    run_compile::{PreparedRunInput, prepare_run},
    run_input::{FrozenAssetKey, FrozenRunAsset, FrozenRunInput, RunReadPolicy},
    runtime_ui_host::RuntimeUiHost,
};
use blueprint::*;
use cell_3d::projection::ResourceVersion;
use cell_3d::{document::*, projection::*};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_runtime::{OwnerKind, RunLimits, RunSession};
use scene_editor_frontend::scene_execution::SceneRenderSource;
use std::{collections::BTreeMap, sync::Arc};
fn asset(key: FrozenAssetKey, kind: db::AssetKind, bytes: Vec<u8>) -> FrozenRunAsset {
    FrozenRunAsset {
        key,
        path: db::AssetPath::new(format!("{}.json", key.asset.as_raw())).unwrap(),
        domain: if kind == db::AssetKind::Prefab {
            "cell.prefab"
        } else {
            "cell.scene"
        }
        .into(),
        kind,
        saved_revision: None,
        author_revision: Some(1),
        dirty: false,
        fingerprint: db::BlobId::for_bytes(&bytes),
        bytes: Arc::new(bytes),
        references: vec![],
        blobs: Default::default(),
    }
}
fn provenance(a: &FrozenRunAsset) -> scene_editor::SceneSourceProvenance {
    scene_editor::SceneSourceProvenance::Author {
        project_revision: cell_project::ProjectRevision::new(1),
        document_revision: 1,
        fingerprint: a.fingerprint,
        dirty: false,
        saved_revision: None,
        author_cursor: None,
    }
}
fn author_node(
    definition: &mut blueprint_editor::BlueprintDefinition,
    ids: &mut SystemIdGenerator,
    template: blueprint_editor::NodeTemplate,
    property: blueprint_editor::NodeProperty,
) -> blueprint_editor::NodeId {
    let graph = definition.main_event_graph.unwrap();
    let id = ids.generate();
    definition.graphs[0]
        .data
        .nodes
        .push(blueprint_editor::NodeData::new(id, template));
    if template.has_dynamic_signature() {
        blueprint_editor::author_signature::configure_node(
            definition,
            graph,
            id,
            property,
            &builtin_operation_specs(),
        )
        .unwrap();
    } else {
        definition.graphs[0].data.nodes.last_mut().unwrap().property = property;
    }
    id
}

fn author_edge(
    definition: &mut blueprint_editor::BlueprintDefinition,
    from: (blueprint_editor::NodeId, &str),
    to: (blueprint_editor::NodeId, &str),
) {
    let data = &mut definition.graphs[0].data;
    let pin = |id, key: &str| {
        let node = data.nodes.iter().find(|node| node.id == id).unwrap();
        (0..node.pin_count())
            .find(|index| node.pin(*index).unwrap().id.as_ref() == key)
            .map(|index| node.pins[index])
            .unwrap()
    };
    let from_pin = pin(from.0, from.1);
    let to_pin = pin(to.0, to.1);
    data.connections.push(blueprint_editor::ConnectionData {
        from_node: from.0,
        from_pin,
        to_node: to.0,
        to_pin,
    });
}

fn behavior(next: Option<db::AssetId>) -> SceneBehaviorAttachment {
    use blueprint_editor::*;
    let mut ids = SystemIdGenerator;
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    definition.main_event_graph = Some(graph);
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Main".into(),
        locals: Vec::new(),
        data: GraphData::default(),
    });
    let mut slot = BehaviorSlot::default();
    let navigation = next.map(|asset| {
        let binding = ids.generate();
        definition.bindings.push(BindingDeclaration {
            id: binding,
            name: "Next scene".into(),
            kind: BindingKind::Resource,
        });
        slot.resources.insert(
            binding,
            SceneBehaviorResource {
                asset,
                revision: None,
                kind: db::AssetKind::Scene,
            },
        );
        binding
    });
    let events: &[(&str, &str)] = if navigation.is_some() {
        &[("behavior.custom", "Navigate")]
    } else {
        &[
            ("scene.ready", "candidate ready"),
            ("scene.closed", "candidate closed"),
        ]
    };
    for &(host_event, message) in events {
        let entry = author_node(
            &mut definition,
            &mut ids,
            NodeTemplate::BeginPlay,
            NodeProperty::None,
        );
        let event = ids.generate();
        definition.events.push(EventDeclaration {
            id: event,
            name: message.into(),
            host_event: (host_event != "behavior.custom").then(|| host_event.into()),
            entry: Some(entry),
            parameters: Vec::new(),
        });
        definition.handlers.push(EventHandlerDeclaration {
            id: ids.generate(),
            event,
            graph,
            entry,
            target: None,
            host_event: host_event.into(),
        });
        let operation = if navigation.is_some() {
            HostOperation::SceneReplace
        } else {
            HostOperation::RuntimeLog
        };
        let call = author_node(
            &mut definition,
            &mut ids,
            if navigation.is_some() {
                NodeTemplate::HostTask
            } else {
                NodeTemplate::HostCommand
            },
            NodeProperty::HostCall(HostCallProperty {
                operation: Some(operation),
                version: 1,
            }),
        );
        let (value, output, input) = if let Some(binding) = navigation {
            (
                author_node(
                    &mut definition,
                    &mut ids,
                    NodeTemplate::GetBinding,
                    NodeProperty::Binding(Some(binding)),
                ),
                "out",
                "resource",
            )
        } else {
            (
                author_node(
                    &mut definition,
                    &mut ids,
                    NodeTemplate::String,
                    NodeProperty::Text(message.into()),
                ),
                "value",
                "value",
            )
        };
        author_edge(&mut definition, (entry, "then"), (call, "exec"));
        author_edge(&mut definition, (value, output), (call, input));
    }
    SceneBehaviorAttachment::from_inline(ids.generate(), EmbeddedBehavior { definition, slot })
}
struct Fixture {
    input: Arc<PreparedRunInput>,
    old: FrozenAssetKey,
    next: FrozenAssetKey,
}
fn fixture(child: bool) -> Fixture {
    let mut ids = SystemIdGenerator;
    let project = ids.generate();
    let old = FrozenAssetKey {
        asset: ids.generate(),
        pinned: None,
    };
    let next = FrozenAssetKey {
        asset: ids.generate(),
        pinned: None,
    };
    let prefab = FrozenAssetKey {
        asset: ids.generate(),
        pinned: None,
    };
    let mut initial = SceneDocument::new("old");
    initial.attachment = Some(behavior(Some(next.asset)));

    let mut candidate = SceneDocument::new("candidate");
    candidate.attachment = Some(behavior(None));

    let prefab_doc = PrefabDocument::new(prefab.asset, "child");

    let mut resources = SceneProjectionResources::default();
    let mut versions = BTreeMap::new();
    if child {
        candidate
            .instantiate_prefab(&mut ids, None, prefab.asset, "candidate child")
            .unwrap();
        let version = ResourceVersion {
            asset: prefab.asset,
            revision: ids.generate(),
        };
        resources.prefabs.insert(
            prefab.asset,
            Arc::new(Versioned {
                version,
                document: prefab_doc.clone(),
            }),
        );
        versions.insert(version, prefab);
    }
    let old_asset = asset(
        old,
        db::AssetKind::Scene,
        serde_json::to_vec(&initial).unwrap(),
    );
    let next_asset = asset(
        next,
        db::AssetKind::Scene,
        serde_json::to_vec(&candidate).unwrap(),
    );
    let prefab_asset = asset(
        prefab,
        db::AssetKind::Prefab,
        serde_json::to_vec(&prefab_doc).unwrap(),
    );
    let mut assets = BTreeMap::from([(old, old_asset.clone()), (next, next_asset.clone())]);
    if child {
        assets.insert(prefab, prefab_asset.clone());
    }
    let snapshot = |a: &FrozenRunAsset,
                    scene: SceneDocument,
                    resources: SceneProjectionResources,
                    versions: &BTreeMap<ResourceVersion, FrozenAssetKey>| {
        let projection =
            project_static_scene(&scene, &resources, Default::default(), &|| false).unwrap();
        Arc::new(scene_editor::SceneResourceSnapshot {
            project_revision: cell_project::ProjectRevision::new(1),
            author_revision: 1,
            author_dirty: false,
            provenance: Some(scene_editor::SceneSnapshotProvenance {
                root_domain: "cell.scene".into(),
                author: provenance(a),
                resources: versions
                    .keys()
                    .map(|&v| (v, provenance(&prefab_asset)))
                    .collect(),
            }),
            stats: Default::default(),
            runtime: std::sync::Arc::new(editor_resources::scene::SceneRuntimeSnapshot {
                project,
                scene_asset: a.key.asset,
                scene,
                resources,
                effects: Default::default(),
                effect_models: Default::default(),
                materials: Default::default(),
                textures: Default::default(),
                animations: Default::default(),
                gaussians: Default::default(),
                audios: Default::default(),
                blocks: Default::default(),
                current_versions: versions.keys().map(|&v| (v.asset, v)).collect(),
                projection,
                demand: cell_3d::display::ResourceDemand::FULL,
                prepared: Default::default(),
                residency_generation: 0,
                readiness: Default::default(),
                root_kind: editor_resources::scene::SceneRootKind::Scene,
                source_identity: None,
                effect_version_aliases: Default::default(),
            }),
        })
    };
    let old_source = snapshot(&old_asset, initial, Default::default(), &Default::default());
    let next_source = snapshot(&next_asset, candidate, resources, &versions);
    let frozen = Arc::new(FrozenRunInput {
        project,
        project_revision: cell_project::ProjectRevision::new(1),
        root: old,
        policy: RunReadPolicy::ConfirmedAuthor,
        fingerprint: db::BlobId::for_bytes(b"runtime rollback"),
        floating: assets.keys().map(|k| (k.asset, *k)).collect(),
        assets,
        payload_bytes_limit: 128 * 1024 * 1024,
        author_cursor: None,
    });
    let mut input = prepare_run(frozen, &builtin_operation_specs()).unwrap();
    input.scenes = BTreeMap::from([
        (
            old,
            Arc::new(PreparedSceneRuntimeInput {
                key: old,
                source: old_source,
                versions: Default::default(),
            }),
        ),
        (
            next,
            Arc::new(PreparedSceneRuntimeInput {
                key: next,
                source: next_source,
                versions,
            }),
        ),
    ]);
    let input = Arc::new(input);
    Fixture { input, old, next }
}
fn prove_silent_failure(child: bool) {
    let f = fixture(child);
    let ui = RuntimeUiHost::new(
        f.input.clone(),
        eui::WidgetFactoryRegistry::default(),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        eui::Theme::default(),
    );
    let mut host = ApplicationRuntimeHost::new(f.input.clone(), ui).unwrap();
    let mut limits = RunLimits::default();
    if child {
        limits.owners = 3;
    } else {
        limits.tasks = 2;
    }
    let mut session = RunSession::new(limits, Default::default()).unwrap();
    session.freeze_resources(f.input.resources.clone()).unwrap();
    let app = session.create_owner(OwnerKind::Application, None).unwrap();
    session.prepare_owner(app, &mut host).unwrap();
    session.mount_owner(app, &mut host).unwrap();
    let old = session.create_owner(OwnerKind::Scene, Some(app)).unwrap();
    let instance = prepare_runtime_instance(&f.input, f.old, &mut session, &mut host, old)
        .unwrap()
        .unwrap();
    session.mount_owner(old, &mut host).unwrap();
    crate::application_run::ApplicationHost::prepare_runtime_children(&mut host, &mut session, old)
        .unwrap();
    host.scene_host.advance(&session, 0.5).unwrap();
    let key = *f.input.programs[&f.old].entries.keys().next().unwrap();
    session.start(instance, key, Default::default()).unwrap();
    session.tick(std::time::Duration::ZERO, &mut host).unwrap();
    assert_eq!(
        host.scene_host.pending_len(),
        1,
        "the real VM must register its application service ticket"
    );
    let (token, time) = {
        let source = host.scene_host.render_source(old).unwrap();
        let snapshot = source.render_snapshot().unwrap();
        (snapshot.run, snapshot.sample)
    };
    let counts = session.observe();
    host.pump(&mut session).unwrap();
    assert_eq!(host.scene_host.active_scene(), Some(old));
    let source = host.scene_host.render_source(old).unwrap();
    let after = source.render_snapshot().unwrap();
    assert_eq!(after.run, token);
    assert_eq!(after.sample, time);
    assert_eq!(session.observe().owners, counts.owners);
    assert_eq!(session.observe().instances, counts.instances);
    assert_eq!(session.observe().tasks, counts.tasks);
    assert!(
        host.logs().next().is_none(),
        "a failed uncommitted candidate must not run ready or closed"
    );
}
#[test]
fn scene_candidate_startup_capacity_failure_destroys_silently_and_keeps_old_scene() {
    prove_silent_failure(false);
}
#[test]
fn scene_candidate_child_capacity_failure_destroys_silently_and_keeps_old_scene() {
    prove_silent_failure(true);
}

#[test]
fn queued_same_owner_replacement_is_cancelled_when_first_service_retires_its_origin() {
    let f = fixture(false);
    let ui = RuntimeUiHost::new(
        f.input.clone(),
        eui::WidgetFactoryRegistry::default(),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        eui::Theme::default(),
    );
    let mut host = ApplicationRuntimeHost::new(f.input.clone(), ui).unwrap();
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session.freeze_resources(f.input.resources.clone()).unwrap();
    let app = session.create_owner(OwnerKind::Application, None).unwrap();
    session.prepare_owner(app, &mut host).unwrap();
    session.mount_owner(app, &mut host).unwrap();
    let old = session.create_owner(OwnerKind::Scene, Some(app)).unwrap();
    let instance = prepare_runtime_instance(&f.input, f.old, &mut session, &mut host, old)
        .unwrap()
        .unwrap();
    session.mount_owner(old, &mut host).unwrap();
    crate::application_run::ApplicationHost::prepare_runtime_children(&mut host, &mut session, old)
        .unwrap();
    let entry = *f.input.programs[&f.old].entries.keys().next().unwrap();
    session.start(instance, entry, Default::default()).unwrap();
    session.start(instance, entry, Default::default()).unwrap();
    session.tick(std::time::Duration::ZERO, &mut host).unwrap();
    assert_eq!(
        host.scene_host.pending_len(),
        1,
        "the first structural safe point retains the owner synchronous barrier; the second invocation is not accepted yet"
    );
    host.pump(&mut session).unwrap();
    let active = host.scene_host.active_scene().unwrap();
    assert_ne!(active, old);
    assert!(session.validate_handle(RuntimeHandle::Owner(old)).is_err());
    assert_eq!(session.observe().owners, 2);
    assert_eq!(session.observe().instances, 1);
    assert_eq!(session.observe().tasks, 1);
    assert_eq!(host.scene_host.pending_len(), 0);
    assert!(
        host.logs().next().is_none(),
        "the unaccepted old-owner invocation cannot install a second candidate or close the accepted one"
    );
    session.tick(std::time::Duration::ZERO, &mut host).unwrap();
    assert_eq!(host.logs().collect::<Vec<_>>(), vec!["candidate ready"]);
    assert_eq!(host.scene_host.active_scene(), Some(active));
}

fn prove_debug_async_scene_install(fail_preparation: bool, another_accepted_service: bool) {
    let f = fixture(false);
    let mut input = Arc::try_unwrap(f.input).ok().unwrap();
    let prepared = input.scenes.remove(&f.next).unwrap();
    let input = Arc::new(input);
    let before = input
        .frozen
        .assets
        .iter()
        .map(|(key, asset)| (*key, asset.bytes.clone()))
        .collect::<BTreeMap<_, _>>();
    let ui = RuntimeUiHost::new(
        input.clone(),
        eui::WidgetFactoryRegistry::default(),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        eui::Theme::default(),
    );
    let mut host = ApplicationRuntimeHost::new(input.clone(), ui).unwrap();
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session.freeze_resources(input.resources.clone()).unwrap();
    let app = session.create_owner(OwnerKind::Application, None).unwrap();
    session.prepare_owner(app, &mut host).unwrap();
    session.mount_owner(app, &mut host).unwrap();
    let old = session.create_owner(OwnerKind::Scene, Some(app)).unwrap();
    let instance = prepare_runtime_instance(&input, f.old, &mut session, &mut host, old)
        .unwrap()
        .unwrap();
    session.mount_owner(old, &mut host).unwrap();
    let entry = *input.programs[&f.old].entries.keys().next().unwrap();
    if another_accepted_service {
        session.start(instance, entry, Default::default()).unwrap();
        session.tick(std::time::Duration::ZERO, &mut host).unwrap();
        assert_eq!(host.scene_host.pending_len(), 1);
    }
    let task = session.start(instance, entry, Default::default()).unwrap();
    let mut lease = session
        .debug_pause(
            TaskHandle {
                instance,
                task,
                generation: 1,
            },
            44,
        )
        .unwrap();
    host.synchronize_gate(cell_runtime::RunState::Paused)
        .unwrap();
    let mut permit = None;
    for _ in 0..32 {
        let report = if lease.core_pause_generation.is_some() {
            session
                .debug_control(&lease, DebugCommand::StepInto, &mut host)
                .unwrap()
        } else {
            session.debug_advance(&lease, &mut host).unwrap()
        };
        if let Some(new_lease) = report.lease {
            lease = new_lease;
        }
        if report.install.is_some() {
            permit = report.install;
            break;
        }
    }
    let permit = permit.expect("real SceneReplace must mint an exact sealed installation permit");
    let identity = permit.identity().clone();
    let pending = 1 + usize::from(another_accepted_service);
    assert_eq!(host.scene_host.pending_len(), pending);
    assert!(!host.debug_install_ready(&session, &identity).unwrap());
    let requests = host.scene_host.take_preparation_requests();
    let request = requests.last().unwrap();
    // Pending polling retains the original move-only permit and old render owner.
    for _ in 0..3 {
        assert!(!host.debug_install_ready(&session, &identity).unwrap());
        assert_eq!(host.scene_host.active_scene(), Some(old));
        assert_eq!(session.observe().state, cell_runtime::RunState::Paused);
        host.pump(&mut session).unwrap();
        assert_eq!(host.scene_host.pending_len(), pending);
    }
    let delivered = if fail_preparation {
        Err("verified asynchronous source failure".into())
    } else {
        Ok(prepared.as_ref().clone())
    };
    assert!(
        host.deliver_scene_preparation(request.sequence, delivered)
            .unwrap()
    );
    assert!(host.debug_install_ready(&session, &identity).unwrap());
    session
        .with_debug_install(permit, |session| {
            host.pump_debug_install(session, &identity)
                .map_err(cell_runtime::RuntimeError::host_failure)
        })
        .unwrap();
    assert_eq!(session.observe().state, cell_runtime::RunState::Paused);
    assert_eq!(
        host.scene_host.pending_len(),
        usize::from(another_accepted_service)
    );
    assert!(
        !host
            .deliver_scene_preparation(request.sequence, Err("late duplicate".into()))
            .unwrap()
    );
    if fail_preparation {
        assert!(
            session
                .service_wait(identity.ticket.unwrap())
                .unwrap()
                .reply_pending
        );
        assert_eq!(host.scene_host.active_scene(), Some(old));
        assert!(session.validate_handle(RuntimeHandle::Owner(old)).is_ok());
        assert_eq!(session.observe().owners, 2);
        let selected = session.debug_selection().unwrap();
        let result = session.debug_control(&selected, DebugCommand::StepInto, &mut host);
        assert!(
            result.is_err()
                || matches!(
                    result.unwrap().state,
                    cell_runtime::DebugTargetState::Faulted
                )
        );
        assert_eq!(session.observe().service_waits, 0);
        assert!(session.debug_targets(16).unwrap().is_empty());
        assert_eq!(session.observe().state, cell_runtime::RunState::Paused);
    } else {
        assert_eq!(
            session.observe().service_waits,
            usize::from(another_accepted_service)
        );
        assert_ne!(host.scene_host.active_scene(), Some(old));
        assert!(session.validate_handle(RuntimeHandle::Owner(old)).is_err());
        // Ready is queued, but no nonselected VM runs while the Run stays paused.
        assert!(host.logs().next().is_none());
    }
    for (key, bytes) in before {
        assert_eq!(input.frozen.assets[&key].bytes, bytes);
    }
    session.stop(&mut host);
    assert_eq!(host.scene_host.pending_len(), 0);
}

#[test]
fn debug_async_scene_pending_retains_permit_then_installs_exactly_once_without_resuming_run() {
    prove_debug_async_scene_install(false, false);
}
#[test]
fn debug_async_scene_failure_drains_receipt_and_keeps_previous_scene() {
    prove_debug_async_scene_install(true, false);
}

#[test]
fn debug_async_scene_exact_permit_preserves_another_accepted_application_request() {
    prove_debug_async_scene_install(false, true);
}
