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
    requested: Option<Key>,
    audio: SoundSamples,
    installed: Option<Key>,
    pub tasks: ProjectTaskHost<Result<Samples, String>>,
}

enum LocalBehaviorPlan {
    None,
    Unsupported(&'static str),
    Runnable(crate::author_run_service::TrialSelection),
}

fn local_behavior(effect: &EffectAsset, version: EffectAuthorVersion) -> LocalBehaviorPlan {
    use blueprint_editor::{BehaviorSource, NodeProperty};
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
    let mut control = false;
    let mut unsupported = false;
    for n in definition.graphs.iter().flat_map(|g| &g.data.nodes) {
        match &n.property {
            NodeProperty::LibraryCall(_) => unsupported = true,
            NodeProperty::HostCall(call) => {
                let Some(op) = call.operation else {
                    unsupported = true;
                    continue;
                };
                if op.identifier().starts_with("effect.") {
                    control = true;
                } else {
                    unsupported = true;
                }
            }
            _ => {}
        }
    }
    if !control {
        return LocalBehaviorPlan::None;
    }
    if unsupported {
        return LocalBehaviorPlan::Unsupported(
            "特效蓝图包含函数库或外部宿主调用，工作台不自动预演，请使用蓝图试跑",
        );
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

fn sample(input: Arc<crate::run_compile::PreparedRunInput>) -> Result<Samples, String> {
    use cell_player::{
        ApplicationRun, application_runtime_host::ApplicationRuntimeHost, driver::AdvanceOptions,
        runtime_ui_host::RuntimeUiHost,
    };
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
    if objects.saturating_mul(ticks.div_ceil(2) as usize + 1) > 65536 {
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
    for i in 0..=ticks.div_ceil(2) {
        if start.elapsed() > Duration::from_secs(4) {
            return Err("特效蓝图预采样超时，请使用蓝图试跑".into());
        }
        let time = Duration::from_secs_f64(f64::from((i * 2).min(ticks)) / f64::from(rate));
        epochs.begin_frame();
        let result = run.drive_frame(
            &mut host,
            time - previous,
            AdvanceOptions::default(),
            epochs.work_epoch(),
        );
        epochs.end_frame();
        result.map_err(|e| e.to_string())?;
        host.take_outputs();
        let (_, controls) = host.effect_host.sample_controls(owner)?;
        samples.push(controls);
        for (id, frames) in &mut audio {
            frames.push(host.effect_host.audio_state(owner, id).unwrap_or_default());
        }
        previous = time;
    }
    run.stop(&mut host);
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
            if requested.is_some() && requested == scope {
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
        if let Some(view) = self.editor_documents.active_effect_mut()
            && view.has_unconfirmed_author_draft()
        {
            let logic = &mut self.particle_workbench.logic;
            if logic.installed.is_some() {
                logic.audio.clear();
                logic.installed = None;
                view.set_behavior_samples(None);
            }
            return;
        }
        let logic = &mut self.particle_workbench.logic;
        let Some((version, _, _)) = scope else {
            logic.installed = None;
            return;
        };
        if scope == logic.installed
            || scope == logic.requested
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
                self.set_status_left(reason.to_owned());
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
        match logic.tasks.dispatch(move || async move {
            let input = prepare_source(
                session.as_ref(),
                request,
                &Default::default(),
                Some(cache),
                Default::default(),
            )
            .await?;
            sample(input)
        }) {
            Ok(ProjectTaskDispatch::Pending) => logic.requested = scope,
            Ok(ProjectTaskDispatch::Busy) => {}
            Err(e) => self.set_status_left(format!("特效蓝图预览失败：{e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
