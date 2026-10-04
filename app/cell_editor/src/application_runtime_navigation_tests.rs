//! Application-scoped Scene navigation through real frozen UI/Scene programs.
use super::tests::{bind, edge, fixture_with_mutator, handler, host_node, node, settle};
use super::*;
use crate::application_run::ApplicationRun;
use blueprint_editor::{BindingKind, NodeProperty, NodeTemplate};
use cell_3d::document::SceneDocument;
use cell_id::SequenceIdGenerator;
use cell_project::ProjectDomainAssetReference;
use cell_runtime::{CancelDisposition, HostTaskLifetime};
use scene_editor_frontend::scene_execution::SceneRenderSource;
use std::time::Duration;

fn navigation(
    _: &mut SceneDocument,
    ui: &mut ui_editor::layout_document::LayoutDocument,
    ids: &mut SequenceIdGenerator,
    scene: db::AssetId,
) {
    let attachment = ui.attachment.as_mut().unwrap();
    let definition = attachment.source.inline_definition_mut().unwrap();
    let target = definition
        .bindings
        .iter()
        .find(|binding| binding.name == "Play")
        .unwrap()
        .id;
    definition
        .handlers
        .retain(|handler| handler.target != Some(target));
    let binding = bind(definition, ids, "NavigationScene", BindingKind::Resource);
    attachment.slot.resources.insert(
        binding,
        ProjectDomainAssetReference {
            asset: scene,
            expected_kind: Some(db::AssetKind::Scene),
            pinned_revision: None,
        },
    );
    let def = definition;
    let (graph, entry) = handler(def, ids, "ui.activate", Some(target));
    let resource = node(
        def,
        ids,
        graph,
        NodeTemplate::GetBinding,
        NodeProperty::Binding(Some(binding)),
    );
    let replace = host_node(def, ids, graph, HostOperation::SceneReplace);
    edge(def, graph, entry, "then", replace, "exec");
    edge(def, graph, resource, "out", replace, "resource");
}
fn application(f: &super::tests::Fixture) -> (ApplicationRun, ApplicationRuntimeHost) {
    let ui = RuntimeUiHost::new(
        f.prepared.clone(),
        Arc::new(eui::WidgetFactoryRegistry::default()),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        eui::Theme::dark(),
    );
    let mut host = ApplicationRuntimeHost::new(f.prepared.clone(), ui).unwrap();
    host.set_region_size("left", math::Vec2::new(400., 400.))
        .unwrap();
    host.set_region_size("right", math::Vec2::new(400., 400.))
        .unwrap();
    let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
    settle(&mut run, &mut host);
    (run, host)
}
fn emit_navigation(
    run: &mut ApplicationRun,
    host: &ApplicationRuntimeHost,
    f: &super::tests::Fixture,
    owner: OwnerHandle,
) {
    let program = f
        .prepared
        .programs
        .values()
        .find(|program| {
            program.graphs.values().any(|graph| {
                graph.nodes.values().any(|node| {
                    matches!(
                        node.kind,
                        NodeKind::HostTask {
                            operation: HostOperation::SceneReplace,
                            ..
                        }
                    )
                })
            })
        })
        .unwrap();
    let key = f
        .prepared
        .programs
        .iter()
        .find(|(_, value)| Arc::ptr_eq(value, program))
        .unwrap()
        .0;
    let plan = &f.prepared.binding_plans[key];
    let object = f.button("Play").into_raw();
    let handler = program
        .handlers
        .iter()
        .find(|handler| {
            handler.host_event == "ui.activate"
                && handler.target.is_some_and(|binding| {
                    matches!(plan.bindings.get(&binding), Some(ResolvedBinding::Local(target))
                if target.object == object && target.owner == plan.binding_owner)
                })
        })
        .unwrap();
    let ResolvedBinding::Local(local) = plan.bindings[&handler.target.unwrap()] else {
        panic!("UI event target must be local");
    };
    let target = LocalSource {
        owner: SourceOwner {
            project: local.owner.project,
            resource: local.owner.asset,
            definition: plan.definition_source.definition,
        },
        kind: local.kind,
        object: local.object,
    };
    let instance = host.behavior_instance(owner).unwrap().unwrap();
    run.session_mut()
        .emit_host_event(instance, "ui.activate", Some(target), Default::default())
        .unwrap();
}

#[test]
fn accepted_ui_navigation_survives_origin_close_and_paused_resume() {
    pollster::block_on(async {
        let f = fixture_with_mutator(Some(navigation)).await;
        let before = serde_json::to_vec(f.session.state()).unwrap();
        let revision = f.session.revision();
        let history = f.session.history_state();
        let (mut run, mut host) = application(&f);
        let old = host.scene_host.active_scene().unwrap();
        let caller = host
            .renderables()
            .iter()
            .find(|region| region.region == "left")
            .unwrap()
            .owner;
        emit_navigation(&mut run, &host, &f, caller);
        run.tick(Duration::ZERO, &mut host).unwrap();
        assert_eq!(host.scene_host.pending_len(), 1);
        run.session_mut().close_owner(caller, &mut host).unwrap();
        run.pause().unwrap();
        host.pump(run.session_mut()).unwrap();
        assert_eq!(host.scene_host.active_scene(), Some(old));
        assert_eq!(host.scene_host.pending_len(), 1);
        run.resume().unwrap();
        settle(&mut run, &mut host);
        assert_ne!(host.scene_host.active_scene(), Some(old));
        assert!(
            run.session()
                .validate_handle(RuntimeHandle::Owner(old))
                .is_err()
        );
        assert_eq!(host.scene_host.pending_len(), 0);
        assert_eq!(serde_json::to_vec(f.session.state()).unwrap(), before);
        assert_eq!(f.session.revision(), revision);
        assert_eq!(f.session.history_state(), history);
    });
}

/// Stress fixture permits two pure navigation Tasks to be accepted before one
/// safe-point pump. All Host calls still use the real Composite dispatcher;
/// production retains its ordinary per-effect safe points.
struct Batch<'a>(&'a mut ApplicationRuntimeHost);
impl HostDispatcher for Batch<'_> {
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        self.0.operation_spec(operation)
    }
    fn task_lifetime(&self, scope: &InvocationScope, operation: HostOperation) -> HostTaskLifetime {
        self.0.task_lifetime(scope, operation)
    }
    fn begin_task(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        args: HostValues,
    ) -> Result<HostTaskHandle, String> {
        self.0.begin_task(scope, call, operation, args)
    }
    fn query(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        args: HostValues,
    ) -> Result<HostValues, String> {
        self.0.query(scope, call, operation, args)
    }
    fn command(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        args: HostValues,
    ) -> Result<HostValues, String> {
        self.0.command(scope, call, operation, args)
    }
    fn cancel_task_with_disposition(
        &mut self,
        scope: &InvocationScope,
        ticket: HostTaskHandle,
        disposition: CancelDisposition,
    ) {
        self.0
            .cancel_task_with_disposition(scope, ticket, disposition);
    }
}
#[test]
fn two_accepted_replacements_commit_after_first_retires_both_ui_origins() {
    pollster::block_on(async {
        let f = fixture_with_mutator(Some(navigation)).await;
        let (mut run, mut host) = application(&f);
        let old = host.scene_host.active_scene().unwrap();
        let callers: Vec<_> = host
            .renderables()
            .iter()
            .map(|region| region.owner)
            .collect();
        for caller in &callers {
            emit_navigation(&mut run, &host, &f, *caller);
        }
        run.session_mut()
            .tick(Duration::ZERO, &mut Batch(&mut host))
            .unwrap();
        assert_eq!(host.scene_host.pending_len(), 2);
        host.pump(run.session_mut()).unwrap();
        let current = host.scene_host.active_scene().unwrap();
        assert_ne!(current, old);
        for caller in callers {
            assert!(
                run.session()
                    .validate_handle(RuntimeHandle::Owner(caller))
                    .is_err()
            );
        }
        // The second replacement closes the first candidate as well as the old root.
        assert_eq!(
            host.logs()
                .filter(|log| log.contains("SCENE_CLOSED"))
                .count(),
            2
        );
        settle(&mut run, &mut host);
        assert_eq!(host.scene_host.active_scene(), Some(current));
        assert_eq!(host.scene_host.pending_len(), 0);
    });
}

#[test]
fn cancelled_preparation_returns_terminal_receipt_and_preserves_old_scene() {
    pollster::block_on(async {
        let f = fixture_with_mutator(Some(navigation)).await;
        let (mut run, mut host) = application(&f);
        let old = host.scene_host.active_scene().unwrap();
        let caller = host
            .renderables()
            .iter()
            .find(|region| region.region == "left")
            .unwrap()
            .owner;
        host.scene_host
            .defer_snapshot_for_test(f.prepared.frozen.root);
        emit_navigation(&mut run, &host, &f, caller);
        run.tick(Duration::ZERO, &mut host).unwrap();
        let request = host.scene_host.take_preparation_requests().pop().unwrap();
        request.context.cancellation.cancel();
        host.pump(run.session_mut()).unwrap();
        assert_eq!(host.scene_host.active_scene(), Some(old));
        assert_eq!(host.scene_host.pending_len(), 0);
        assert!(
            !host
                .scene_host
                .deliver_preparation(
                    request.sequence,
                    Ok(f.prepared.scenes[&f.prepared.frozen.root].as_ref().clone())
                )
                .unwrap()
        );
        settle(&mut run, &mut host);
        assert_eq!(run.observe().state, RunState::Running);
        assert_eq!(run.observe().tasks, 0);
        assert_eq!(host.scene_host.active_scene(), Some(old));
    });
}

#[test]
fn application_stop_cancels_detached_navigation_and_rejects_late_resource() {
    pollster::block_on(async {
        let f = fixture_with_mutator(Some(navigation)).await;
        let (mut run, mut host) = application(&f);
        let caller = host
            .renderables()
            .iter()
            .find(|region| region.region == "left")
            .unwrap()
            .owner;
        host.scene_host
            .defer_snapshot_for_test(f.prepared.frozen.root);
        emit_navigation(&mut run, &host, &f, caller);
        run.tick(Duration::ZERO, &mut host).unwrap();
        let request = host.scene_host.take_preparation_requests().pop().unwrap();
        run.session_mut().close_owner(caller, &mut host).unwrap();
        assert!(!request.context.cancellation.is_cancelled());
        run.stop(&mut host);
        assert!(request.context.cancellation.is_cancelled());
        assert_eq!(host.scene_host.pending_len(), 0);
        assert!(
            !host
                .scene_host
                .deliver_preparation(
                    request.sequence,
                    Ok(f.prepared.scenes[&f.prepared.frozen.root].as_ref().clone())
                )
                .unwrap()
        );
    });
}

#[test]
fn prefab_trial_uses_frozen_model_draws_and_starts_selected_ready_graph_once() {
    pollster::block_on(async {
        let f = fixture_with_mutator(None).await;
        let before = serde_json::to_vec(f.session.state()).unwrap();
        let key = *f
            .prepared
            .frozen
            .assets
            .iter()
            .find(|(_, asset)| asset.kind == db::AssetKind::Prefab)
            .unwrap()
            .0;
        let doc = scene_editor::PrefabProjectAdapter::new()
            .decode(&f.prepared.frozen.assets[&key].bytes)
            .unwrap();
        let def = doc
            .scene
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap();
        let ready = def
            .handlers
            .iter()
            .find(|handler| handler.host_event == "prefab.ready")
            .unwrap();
        let mut frozen = f.prepared.frozen.as_ref().clone();
        frozen.root = key;
        let context = crate::blueprint_actions::BlueprintEditContext {
            project: frozen.project,
            asset: key.asset,
            graph: blueprint_editor::GraphTarget::Definition {
                definition: def.id,
                graph: ready.graph,
            },
            project_revision: frozen.project_revision,
            document_revision: frozen.assets[&key].author_revision.unwrap(),
        };
        let mut prepared = crate::run_compile::prepare_graph_trial_from_entry(
            Arc::new(frozen),
            &builtin_operation_specs(),
            context,
            Some(ready.entry),
        )
        .unwrap();
        prepared.scenes = f.prepared.scenes.clone();
        let prepared = Arc::new(prepared);
        let ui = RuntimeUiHost::new(
            prepared.clone(),
            Arc::new(eui::WidgetFactoryRegistry::default()),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            eui::Theme::dark(),
        );
        let mut host = ApplicationRuntimeHost::new(prepared.clone(), ui).unwrap();
        let mut run = ApplicationRun::start(prepared, &mut host).unwrap();
        settle(&mut run, &mut host);
        let root = run.root_owner();
        assert_eq!(host.scene_host.active_scene(), Some(root));
        let render = host.scene_host.render_source(root).unwrap();
        let snapshot = render.render_snapshot().unwrap();
        assert!(
            !snapshot.projection.draws.is_empty(),
            "real frozen Model must be available without author Scene owner"
        );
        drop(snapshot);
        drop(render);
        assert_eq!(
            host.logs()
                .filter(|log| log.contains("ENGINE_READY"))
                .count(),
            1
        );
        assert_eq!(serde_json::to_vec(f.session.state()).unwrap(), before);
        run.stop(&mut host);
    });
}
