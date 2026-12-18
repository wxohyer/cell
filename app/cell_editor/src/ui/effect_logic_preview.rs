//! Scrubbable projection of local, effect-only Blueprint behavior.
//! No VM state, player objects or command history are retained in the document.
use super::CellEditor;
use crate::author_run_service::{AuthorRunEntry, AuthorRunRequest, prepare_source};
use asset_preview::effect_author_inspector::{EffectAuthorVersion, EffectViewLease};
use cell_3d::{
    asset::LocalId,
    effects::{EffectAsset, EffectControls},
};
use cell_player::runtime_effect_host::EffectAudioState;
use cell_project::task_host::{ProjectTaskDispatch, ProjectTaskHost};
use cell_storage::{CancellationToken, OperationContext};
use std::{sync::Arc, time::Duration};

type Key = (EffectAuthorVersion, EffectViewLease, u64);
type SoundSamples = std::collections::BTreeMap<LocalId, Vec<EffectAudioState>>;

pub(super) struct Samples {
    controls: Arc<[EffectControls]>,
    audio: SoundSamples,
}

impl LogicPreview {
    pub(super) fn audio_at(
        &self,
        id: &LocalId,
        seconds: f64,
        rate: u32,
    ) -> Option<EffectAudioState> {
        let samples = self.audio.get(id)?;
        let step = 2. / f64::from(rate);
        let index = ((seconds / step + 1e-8).floor() as usize).min(samples.len().saturating_sub(1));
        let mut state = *samples.get(index)?;
        if state.playing {
            state.position_seconds += (seconds - index as f64 * step).max(0.);
        }
        Some(state)
    }
}

#[derive(Default)]
pub(super) struct LogicPreview {
    requested: Option<(Key, CancellationToken)>,
    audio: SoundSamples,
    installed: Option<Key>,
    pub tasks: ProjectTaskHost<Result<Samples, String>>,
}

enum LocalBehaviorPlan {
    None,
    Unsupported(String),
    Runnable(crate::author_run_service::TrialSelection),
}

fn local_behavior(effect: &EffectAsset, version: EffectAuthorVersion) -> LocalBehaviorPlan {
    use blueprint_editor::BehaviorSource;
    let Some(BehaviorSource::Inline { definition }) = effect.attachment.as_ref().map(|a| &a.source)
    else {
        return LocalBehaviorPlan::None;
    };
    let Some(ready) = definition
        .handlers
        .iter()
        .find(|h| h.target.is_none() && h.host_event == "effect.ready")
    else {
        return LocalBehaviorPlan::None;
    };
    match ready_support(definition, ready.graph, ready.entry) {
        Ok(true) => {}
        Ok(false) => return LocalBehaviorPlan::None,
        Err(reason) => {
            return LocalBehaviorPlan::Unsupported(format!(
                "特效蓝图未自动预演：{reason}。请使用蓝图试跑"
            ));
        }
    }
    LocalBehaviorPlan::Runnable(crate::author_run_service::TrialSelection {
        project: version.project,
        asset: version.asset,
        project_revision: version.project_revision,
        document_revision: version.author_revision,
        definition: definition.id,
        graph: ready.graph,
        selected: Some(ready.entry),
    })
}

// Keep this gate aligned with the compiler's one-shot entry, including flow,
// data dependencies, local functions/tasks and disabled nodes.
fn ready_support(
    definition: &blueprint_editor::BlueprintDefinition,
    graph: blueprint_editor::GraphId,
    entry: blueprint_editor::NodeId,
) -> Result<bool, String> {
    use blueprint_editor::{NodeProperty, NodeTemplate};
    let closure =
        blueprint_editor::program_compiler::trial_definition(definition, graph, Some(entry))
            .map_err(|error| error.describe(definition))?;
    let mut has_effect_operation = false;
    for node in closure.graphs.iter().flat_map(|g| &g.data.nodes) {
        match &node.property {
            NodeProperty::HostCall(call) => {
                let operation = call.operation.ok_or("入口可达的宿主节点未配置操作")?;
                if !supports_bake_operation(operation) {
                    return Err(format!(
                        "入口可达的宿主操作 {} 不支持预采样",
                        operation.identifier()
                    ));
                }
                has_effect_operation = true;
            }
            NodeProperty::LibraryCall(_) => return Err("入口可达的函数库调用不支持预采样".into()),
            _ if matches!(
                node.template,
                NodeTemplate::PublicCall
                    | NodeTemplate::GetPublicProperty
                    | NodeTemplate::SetPublicProperty
                    | NodeTemplate::SubscribePublicSignal
            ) =>
            {
                return Err("入口可达的外部接口不支持预采样".into());
            }
            _ => {}
        }
    }
    Ok(has_effect_operation)
}

fn supports_bake_operation(operation: blueprint::HostOperation) -> bool {
    use blueprint::{HostOperationKind, ObjectKind};
    // Require an operation implemented by the isolated Effect receiver, never a
    // generic command (audio/scene/etc.), async task, or lifecycle operation.
    static EFFECT_OPERATIONS: std::sync::LazyLock<
        std::collections::BTreeSet<blueprint::HostOperation>,
    > = std::sync::LazyLock::new(|| {
        blueprint::builtin_operation_specs()
            .into_iter()
            .filter(|spec| {
                spec.operation.identifier().starts_with("effect.")
                    && spec.kind != HostOperationKind::Task
                    && !spec.operation.queues_lifecycle_boundary()
                    && matches!(
                        spec.inputs.first().and_then(|p| p.object_kind),
                        Some(
                            ObjectKind::EffectInstance
                                | ObjectKind::EffectSound
                                | ObjectKind::EffectAnchor
                                | ObjectKind::EffectParticleSystem
                                | ObjectKind::EffectEmitter
                                | ObjectKind::EffectFireSimulation
                                | ObjectKind::EffectFireEmitter
                        )
                    )
            })
            .map(|spec| spec.operation)
            .collect()
    });
    EFFECT_OPERATIONS.contains(&operation)
}

#[cfg(target_arch = "wasm32")]
async fn browser_turn() -> Result<(), String> {
    let window = web_sys::window().ok_or("特效预采样缺少浏览器窗口")?;
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        if let Err(error) =
            window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 0)
        {
            let _ = reject.call1(&wasm_bindgen::JsValue::UNDEFINED, &error);
        }
    });
    // A resolved Promise (microtask only) would still block input and rendering.
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map(|_| ())
        .map_err(|_| "浏览器无法调度特效预采样".into())
}

async fn sample(
    input: Arc<crate::run_compile::PreparedRunInput>,
    cancellation: CancellationToken,
) -> Result<Samples, String> {
    use cell_player::{
        ApplicationRun, application_runtime_host::ApplicationRuntimeHost, driver::AdvanceOptions,
        runtime_ui_host::RuntimeUiHost,
    };
    let program = input
        .programs
        .get(&input.frozen.root)
        .ok_or("特效运行程序不存在")?;
    // Guard the actual frozen program too; an authored projection is never
    // authority to execute unrelated or compiler-injected operations.
    if !program.required_library_calls.is_empty()
        || program
            .required_specs
            .iter()
            .any(|spec| !supports_bake_operation(spec.operation))
    {
        return Err("冻结的入口含不支持预采样的宿主或函数库调用".into());
    }
    if cancellation.is_cancelled() {
        return Err("特效蓝图预采样已取消".into());
    }
    #[cfg(target_arch = "wasm32")]
    browser_turn().await?;
    let registry = eui::WidgetFactoryRegistry::default();
    let input = crate::author_run_service::prepare_player(&input, &registry)?;
    let effect = input
        .effects
        .get(&input.frozen.root)
        .ok_or("特效运行输入不存在")?;
    let ticks = effect.duration_ticks;
    let rate = effect.tick_rate;
    // Bound retained snapshots independently of the VM’s per-frame step budget.
    let objects = effect
        .systems
        .iter()
        .map(|s| s.fire().map_or(1, |f| 1 + f.objects.len()))
        .sum::<usize>()
        + effect.emitters().count()
        + effect.anchors.len()
        + effect.sound_objects().count();
    if objects
        .max(1)
        .saturating_mul(ticks.div_ceil(2) as usize + 1)
        > 65536
    {
        return Err("预览控制快照超出预算，请使用蓝图试跑".into());
    }
    let ui = RuntimeUiHost::new(
        input.clone(),
        registry,
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        eui::Theme::default(),
    );
    let mut host = ApplicationRuntimeHost::new(input.clone(), ui)?;
    host.set_effect_audio_enabled(false);
    let mut audio: SoundSamples = effect.sound_objects().map(|s| (s.id, Vec::new())).collect();
    let mut run = ApplicationRun::start(input, &mut host)?;
    let owner = run.root_owner();
    let mut epochs = cell_player::functions::diagnostics::LibraryAdvanceDriver::default();
    let mut samples = Vec::new();
    let mut previous = Duration::ZERO;
    let start = web_time::Instant::now();
    #[cfg(target_arch = "wasm32")]
    let mut slice_start = web_time::Instant::now();
    let result: Result<(), String> = 'bake: {
        for i in 0..=ticks.div_ceil(2) {
            #[cfg(target_arch = "wasm32")]
            if i != 0 && (i % 8 == 0 || slice_start.elapsed() >= Duration::from_millis(4)) {
                if let Err(error) = browser_turn().await {
                    break 'bake Err(error);
                }
                slice_start = web_time::Instant::now();
            }
            if cancellation.is_cancelled() {
                break 'bake Err("特效蓝图预采样已取消".into());
            }
            if start.elapsed() > Duration::from_secs(4) {
                break 'bake Err("特效蓝图预采样超时，请使用蓝图试跑".into());
            }
            let time = Duration::from_secs_f64(
                f64::from(i.saturating_mul(2).min(ticks)) / f64::from(rate),
            );
            epochs.begin_frame();
            let result = run.drive_frame(
                &mut host,
                time - previous,
                AdvanceOptions::default(),
                epochs.work_epoch(),
            );
            epochs.end_frame();
            if let Err(error) = result {
                break 'bake Err(error.to_string());
            }
            host.take_outputs();
            let (_, controls) = match host.effect_host.sample_controls(owner) {
                Ok(controls) => controls,
                Err(error) => break 'bake Err(error),
            };
            samples.push(controls);
            for (id, frames) in &mut audio {
                frames.push(host.effect_host.audio_state(owner, id).unwrap_or_default());
            }
            previous = time;
        }
        Ok(())
    };
    run.stop(&mut host);
    result?;
    // Decide once per bake which clips need loading. Keep the silent lead-in
    // for delayed cues so seeks before the first event remain silent.
    audio.retain(|_, frames| frames.iter().any(|s| s.playing));
    Ok(Samples {
        controls: samples.into(),
        audio,
    })
}

impl CellEditor {
    pub(super) fn sync_effect_logic_preview(&mut self) {
        let logic = &mut self.particle_workbench.logic;
        let scope = self.editor_documents.active_effect().and_then(|view| {
            if view.has_unconfirmed_author_draft() {
                return None;
            }
            let asset = self.project_controller.active_document()?.0;
            let frame = self.project_controller.effect_author_frame(asset)?;
            let author = frame.author?;
            let v = EffectAuthorVersion {
                project: frame.project,
                asset,
                project_revision: frame.project_revision,
                author_revision: author.document.revision,
            };
            Some((
                v,
                view.particle_author_lease(),
                self.project_controller.application_session_generation(),
            ))
        });
        if let Some((key, cancellation)) = &logic.requested
            && Some(*key) != scope
        {
            // Permanent invalidation of the outstanding request, including
            // an A → B → A return to the same confirmed snapshot.
            cancellation.cancel();
        }
        if logic.installed != scope {
            logic.audio.clear();
            logic.installed = None;
            if let Some(view) = self.editor_documents.active_effect_mut() {
                view.set_behavior_samples(None);
            }
        }
        let logic = &mut self.particle_workbench.logic;
        if let Some(result) = logic.tasks.poll() {
            let requested = logic.requested.take();
            if requested.is_some_and(|(key, cancellation)| {
                Some(key) == scope && !cancellation.is_cancelled()
            }) {
                logic.installed = scope;
                match result.map_err(|e| e.to_string()).and_then(|v| v) {
                    Ok(samples) => {
                        if let Some(view) = self.editor_documents.active_effect_mut() {
                            logic.audio = samples.audio;
                            view.set_behavior_samples(Some(samples.controls));
                        }
                    }
                    Err(e) => self.set_status_left(format!("特效蓝图预览失败：{e}")),
                }
            }
        }
        let logic = &mut self.particle_workbench.logic;
        let Some(key @ (version, _, _)) = scope else {
            logic.installed = None;
            return;
        };
        if scope == logic.installed
            || logic.tasks.is_pending()
            || self.project_controller.has_pending_operation()
        {
            return;
        }
        let Some(view) = self.editor_documents.active_effect_mut() else {
            return;
        };
        let Some(effect) = view.particle_preview_asset() else {
            return;
        };
        let selection = match local_behavior(effect, version) {
            LocalBehaviorPlan::Runnable(selection) => selection,
            LocalBehaviorPlan::None => {
                logic.installed = scope;
                view.set_behavior_samples(None);
                return;
            }
            LocalBehaviorPlan::Unsupported(reason) => {
                logic.installed = scope;
                view.set_behavior_samples(None);
                self.set_status_left(reason);
                return;
            }
        };
        view.set_behavior_samples(None);
        logic.installed = None;
        let Ok((session, revision, _)) = self.project_controller.application_run_source() else {
            return;
        };
        let Ok(author_cursor) = session.author_cursor() else {
            return;
        };
        let request = AuthorRunRequest {
            project: version.project,
            revision,
            author_cursor,
            policy: crate::run_input::RunReadPolicy::ConfirmedAuthor,
            entry: AuthorRunEntry::GraphTrial(selection),
            limits: Default::default(),
        };
        let cache = self.project_controller.application_resource_cache();
        let context = OperationContext::default();
        let cancellation = context.cancellation.clone();
        match logic.tasks.dispatch(move || async move {
            #[cfg(target_arch = "wasm32")]
            browser_turn().await?;
            let input = prepare_source(
                session.as_ref(),
                request,
                &Default::default(),
                Some(cache),
                context.clone(),
            )
            .await?;
            sample(input, context.cancellation).await
        }) {
            Ok(ProjectTaskDispatch::Pending) => logic.requested = Some((key, cancellation)),
            Ok(ProjectTaskDispatch::Busy) => {}
            Err(e) => self.set_status_left(format!("特效蓝图预览失败：{e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_bake_ignores_detached_library_but_rejects_reachable_external_host_call() {
        use blueprint::HostOperation::{EffectPlay, RuntimeLog};
        use blueprint_editor::{
            BlueprintDefinition, ConnectionData, EventDeclaration, EventHandlerDeclaration,
            GraphDefinition, HostCallProperty, NodeData, NodeProperty, NodeTemplate, PinDirection,
            PinType, author_signature,
        };
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};

        let mut ids = SequenceIdGenerator::new(920_000_000);
        let graph = ids.generate();
        let mut definition = BlueprintDefinition::new(ids.generate());
        definition.main_event_graph = Some(graph);
        let entry = ids.generate();
        let event = ids.generate();
        let effect = ids.generate();
        let external = ids.generate();
        definition.events.push(EventDeclaration {
            host_event: Some("effect.ready".into()),
            entry: Some(entry),
            id: event,
            name: "effect.ready".into(),
            parameters: vec![],
        });
        definition.handlers.push(EventHandlerDeclaration {
            id: ids.generate(),
            event,
            graph,
            entry,
            target: None,
            host_event: "effect.ready".into(),
        });
        definition.graphs.push(GraphDefinition {
            locals: vec![],
            id: graph,
            name: "Main".into(),
            data: blueprint_editor::GraphData {
                nodes: vec![
                    NodeData::new(entry, NodeTemplate::BeginPlay),
                    NodeData::new(effect, NodeTemplate::HostCommand),
                    NodeData::new(external, NodeTemplate::HostCommand),
                    NodeData::new(ids.generate(), NodeTemplate::LibraryCall),
                ],
                ..Default::default()
            },
        });
        for (node, operation) in [(effect, EffectPlay), (external, RuntimeLog)] {
            author_signature::configure_node(
                &mut definition,
                graph,
                node,
                NodeProperty::HostCall(HostCallProperty {
                    operation: Some(operation),
                    version: 1,
                }),
                &blueprint::builtin_operation_specs(),
            )
            .unwrap();
        }
        let pin = |node: &NodeData, direction| {
            (0..node.pin_count())
                .find(|i| {
                    node.pin(*i)
                        .is_some_and(|p| p.direction == direction && p.data_type == PinType::Flow)
                })
                .map(|i| node.pins[i])
                .unwrap()
        };
        let out = pin(&definition.graphs[0].data.nodes[0], PinDirection::Output);
        assert_eq!(ready_support(&definition, graph, entry), Ok(false));
        let input = pin(&definition.graphs[0].data.nodes[1], PinDirection::Input);
        definition.graphs[0].data.connections.push(ConnectionData {
            from_node: entry,
            from_pin: out,
            to_node: effect,
            to_pin: input,
        });
        assert_eq!(ready_support(&definition, graph, entry), Ok(true));

        let input = pin(&definition.graphs[0].data.nodes[2], PinDirection::Input);
        let edge = &mut definition.graphs[0].data.connections[0];
        edge.to_node = external;
        edge.to_pin = input;
        let reason = ready_support(&definition, graph, entry).unwrap_err();
        assert!(reason.contains(RuntimeLog.identifier()), "{reason}");
    }

    #[test]
    fn preview_operation_catalog_admits_local_sound_but_not_global_audio() {
        use blueprint::HostOperation::*;
        assert!(supports_bake_operation(EffectSoundPlay));
        assert!(supports_bake_operation(EffectSetEmitterEnabled));
        assert!(!supports_bake_operation(EffectPlayAudio));
        assert!(!supports_bake_operation(AudioPlayOneShot));
        assert!(!supports_bake_operation(BlueprintCreate));
    }

    #[test]
    fn audio_preview_follows_blueprint_cues_without_anticipating_the_next_step() {
        let mut logic = LogicPreview::default();
        let id = LocalId::new("voice").unwrap();
        let other = LocalId::new("music").unwrap();
        assert!(logic.audio_at(&id, 0., 120).is_none());
        let initial = EffectAudioState::default();
        let cue = EffectAudioState {
            playing: true,
            generation: 1,
            position_seconds: 2.,
            ..initial
        };
        let paused = EffectAudioState {
            playing: false,
            paused: true,
            position_seconds: 2.02,
            ..cue
        };
        logic
            .audio
            .insert(id.clone(), vec![initial, cue, paused, initial]);
        logic.audio.insert(other.clone(), vec![initial; 4]);
        assert!(!logic.audio_at(&id, 0.019, 100).unwrap().playing);
        assert!((logic.audio_at(&id, 0.025, 100).unwrap().position_seconds - 2.005).abs() < 1e-8);
        assert_eq!(logic.audio_at(&other, 0.025, 100), Some(initial));
        assert_eq!(logic.audio_at(&id, 0.049, 100), Some(paused));
        assert_eq!(logic.audio_at(&id, 0.06, 100), Some(initial));
        assert_eq!(logic.audio_at(&id, 0., 100), Some(initial));
    }
}
