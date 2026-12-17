//! The single domain/VM advance sequence used by editor preview and players.
//! Source authorization and platform presentation stay outside this boundary.
use crate::{
    application_runtime_host::ApplicationRuntimeHost, functions::diagnostics::LibraryAdvanceEpoch,
};
use cell_runtime::{RunSession, RunState, TickReport};
use std::{fmt, time::Duration};

#[derive(Clone, Copy, Debug)]
pub struct AdvanceOptions {
    /// Current source admission, supplied by the trusted composition root.
    pub authorized: bool,
    /// Busy admission can drain receipts while suspending new VM/domain work.
    pub may_advance: bool,
    /// Service turns use zero simulation time and do not sample presentation.
    pub presentation: bool,
}
impl Default for AdvanceOptions {
    fn default() -> Self {
        Self {
            authorized: true,
            may_advance: true,
            presentation: true,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdvanceStage {
    Admission,
    Budget,
    Completion,
    Installation,
    Scene,
    QueryInvalidation,
    Tick,
}
impl AdvanceStage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Admission => "发行执行许可已失效",
            Self::Budget => "运行驱动预算已耗尽",
            Self::Completion => "外部函数结果接纳失败",
            Self::Installation => "运行对象安装失败",
            Self::Scene => "场景采样失败，运行已终止",
            Self::QueryInvalidation => "场景查询缓存失效失败，运行已终止",
            Self::Tick => "运行时间片失败",
        }
    }
}
#[derive(Debug)]
pub struct AdvanceError {
    pub stage: AdvanceStage,
    pub message: String,
    /// Preserves the original startup-debug boundary even for a failed tick.
    pub tick_attempted: bool,
    /// A successful VM slice remains observable if a later installation fails.
    pub partial_tick: Option<TickReport>,
}
impl fmt::Display for AdvanceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.stage.label(), self.message)
    }
}
impl std::error::Error for AdvanceError {}
#[derive(Debug, Default)]
pub struct AdvanceReport {
    pub tick: Option<TickReport>,
    pub request_progress: bool,
}

pub(crate) fn advance_session(
    session: &mut RunSession,
    host: &mut ApplicationRuntimeHost,
    delta: Duration,
    options: AdvanceOptions,
    epoch: Option<LibraryAdvanceEpoch>,
) -> Result<AdvanceReport, AdvanceError> {
    let delta = if options.presentation {
        delta
    } else {
        Duration::ZERO
    };
    let mut tick_attempted = false;
    let mut report = AdvanceReport::default();
    let result = (|| -> Result<(), (AdvanceStage, String)> {
        let state = session.observe().state;
        if options.authorized
            && ((options.may_advance && state == RunState::Running)
                || (matches!(state, RunState::Running | RunState::Paused)
                    && host.builtin_work_ready()))
        {
            let epoch = epoch.ok_or((AdvanceStage::Budget, "运行驱动预算代次耗尽".into()))?;
            host.begin_library_advance_for_epoch(epoch);
        }
        if options.authorized
            && matches!(
                session.observe().state,
                RunState::Running | RunState::Paused
            )
        {
            host.drain_library_completions(session)
                .map_err(|e| (AdvanceStage::Completion, e))?;
        }
        if options.may_advance && options.authorized && session.observe().state == RunState::Running
        {
            host.pump(session)
                .map_err(|e| (AdvanceStage::Installation, e))?;
            if options.presentation && session.observe().state == RunState::Running {
                let scene_changed = host
                    .scene_host
                    .advance(session, delta.as_secs_f64())
                    .map_err(|e| (AdvanceStage::Scene, e.to_string()))?;
                let effect_changed = host
                    .effect_host
                    .advance(session, delta.as_secs_f64())
                    .map_err(|e| (AdvanceStage::Scene, e))?;
                if scene_changed || effect_changed {
                    session
                        .notify_library_query_changed()
                        .map_err(|e| (AdvanceStage::QueryInvalidation, e.to_string()))?;
                }
            }
            if session.observe().state == RunState::Running {
                tick_attempted = true;
                report.tick = Some(
                    session
                        .tick(delta, host)
                        .map_err(|e| (AdvanceStage::Tick, e.to_string()))?,
                );
            }
            if session.observe().state == RunState::Running {
                host.pump(session)
                    .map_err(|e| (AdvanceStage::Installation, e))?;
            }
        }
        if !options.presentation
            && options.authorized
            && session.observe().state == RunState::Running
        {
            // A VM slice may free FIFO capacity. Retry the same frozen candidate;
            // the completed worker is not required to notify a second time.
            host.drain_library_completions(session)
                .map_err(|e| (AdvanceStage::Completion, e))?;
        }
        let observation = session.observe();
        report.request_progress = options.may_advance
            && options.authorized
            && observation.state == RunState::Running
            && ((!options.presentation
                && (observation.ready_items > 0 || observation.queued_events > 0))
                || host.builtin_work_ready());
        Ok(())
    })();
    match result {
        Ok(()) => Ok(report),
        Err((stage, message)) => {
            session.stop(host);
            Err(AdvanceError {
                stage,
                message,
                tick_attempted,
                partial_tick: report.tick,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ApplicationRun, functions::diagnostics::LibraryAdvanceDriver, prepared::*};
    use std::{collections::BTreeMap, sync::Arc};
    fn key(key: crate::RuntimeAssetKey) -> FrozenAssetKey {
        FrozenAssetKey {
            asset: db::AssetId::from_raw(key.asset),
            pinned: key.pinned.map(db::AssetRevisionId::from_raw),
        }
    }
    fn fixture() -> (Arc<PreparedPlayerInput>, blueprint_definition::VariableId) {
        let (raw, variable) = crate::tests::fixture();
        let root = key(raw.root);
        let assets = raw
            .assets
            .into_iter()
            .map(|(k, a)| {
                let k = key(k);
                (
                    k,
                    PlayerRunAsset {
                        key: k,
                        path: db::AssetPath::new("Main.bp").unwrap(),
                        kind: db::AssetKind::Blueprint,
                        fingerprint: db::BlobId::for_bytes(b"runtime"),
                        source: Some(a.source),
                        logical_bytes: 0,
                        audio: None,
                    },
                )
            })
            .collect();
        (
            Arc::new(PreparedPlayerInput {
                published_content_id: None,
                installation: None,
                library_catalog: Arc::new(crate::functions::builtin::catalog().to_vec()),
                function_libraries: Arc::default(),
                sync_functions: Arc::default(),
                frozen: Arc::new(PlayerResourceDirectory {
                    project: db::ProjectId::from_raw(raw.project),
                    root,
                    assets,
                    floating: BTreeMap::new(),
                }),
                entry: RunEntryKind::Blueprint,
                entry_policy: RuntimeEntryPolicy::ProjectMain,
                programs: raw.programs.into_iter().map(|(k, p)| (key(k), p)).collect(),
                binding_plans: raw
                    .binding_plans
                    .into_iter()
                    .map(|(k, p)| (key(k), p))
                    .collect(),
                resources: raw.resources,
                library_types: vec![],
                scenes: BTreeMap::new(),
                effects: BTreeMap::new(),
                ui_documents: BTreeMap::new(),
                constructor_overrides: BTreeMap::new(),
                resource_retention: Vec::new(),
                #[cfg(all(unix, not(target_arch = "wasm32")))]
                native_helper: None,
            }),
            variable,
        )
    }
    #[test]
    fn busy_and_paused_turns_preserve_vm_and_service_turns_do_not_advance_clock() {
        let (input, variable) = fixture();
        let ui = crate::ui::host::RuntimeUiHost::new(
            input.clone(),
            eui::WidgetFactoryRegistry::default(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            eui::Theme::default(),
        );
        let mut host = ApplicationRuntimeHost::new(input.clone(), ui).unwrap();
        let mut run = ApplicationRun::start(input, &mut host).unwrap();
        let instance = run.root_instance().unwrap();
        let mut epochs = LibraryAdvanceDriver::default();
        let report = run
            .drive_frame(
                &mut host,
                Duration::from_secs(1),
                AdvanceOptions {
                    may_advance: false,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        assert!(report.tick.is_none());
        assert_eq!(
            run.session().variable(instance, variable).unwrap(),
            blueprint::Value::Int(0)
        );
        assert_eq!(run.observe().active_time, Duration::ZERO);
        run.pause().unwrap();
        let report = run
            .drive_frame(&mut host, Duration::from_secs(1), Default::default(), None)
            .unwrap();
        assert!(report.tick.is_none());
        assert_eq!(run.observe().active_time, Duration::ZERO);
        run.resume().unwrap();
        epochs.begin_frame();
        let report = run
            .drive_frame(
                &mut host,
                Duration::from_secs(30),
                AdvanceOptions {
                    presentation: false,
                    ..Default::default()
                },
                epochs.work_epoch(),
            )
            .unwrap();
        epochs.end_frame();
        assert!(report.tick.is_some());
        assert_eq!(
            run.session().variable(instance, variable).unwrap(),
            blueprint::Value::Int(42)
        );
        assert_eq!(run.observe().active_time, Duration::ZERO);
        run.stop(&mut host);
    }
    fn host(input: Arc<PreparedPlayerInput>) -> ApplicationRuntimeHost {
        let ui = crate::ui::host::RuntimeUiHost::new(
            input.clone(),
            eui::WidgetFactoryRegistry::default(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            eui::Theme::default(),
        );
        ApplicationRuntimeHost::new(input, ui).unwrap()
    }
    fn released_input() -> Arc<PreparedPlayerInput> {
        let (mut input, _) = fixture();
        let prepared = Arc::get_mut(&mut input).unwrap();
        prepared.published_content_id = Some([7; 32]);
        prepared.installation =
            Some(crate::functions::FunctionInstallationLease::new([7; 32], &[]).unwrap());
        input
    }
    #[test]
    fn published_input_cannot_start_two_runs_or_restart_after_stop() {
        let input = released_input();
        let mut first_host = host(input.clone());
        let mut second_host = host(input.clone());
        let mut first = ApplicationRun::start(input.clone(), &mut first_host).unwrap();
        assert!(ApplicationRun::start(input.clone(), &mut second_host).is_err());
        // A rejected second candidate cannot revoke the first running install.
        assert!(input.installation.as_ref().unwrap().is_active());
        first.tick(Duration::ZERO, &mut first_host).unwrap();
        first.stop(&mut first_host);
        assert!(!input.installation.as_ref().unwrap().is_active());
        assert!(ApplicationRun::start(input.clone(), &mut second_host).is_err());
        assert!(
            ApplicationRuntimeHost::new(
                input.clone(),
                crate::ui::host::RuntimeUiHost::new(
                    input,
                    eui::WidgetFactoryRegistry::default(),
                    eui::FontAtlas::default_shared(),
                    eui::UiTextureAtlas::default_shared(),
                    eui::Theme::default()
                )
            )
            .is_err()
        );
    }
    #[test]
    fn dropped_and_failed_candidates_retire_their_installation() {
        let input = released_input();
        let mut active_host = host(input.clone());
        let run = ApplicationRun::start(input.clone(), &mut active_host).unwrap();
        drop(run);
        assert!(!input.installation.as_ref().unwrap().is_active());

        let mut invalid = released_input();
        Arc::get_mut(&mut invalid).unwrap().binding_plans.clear();
        let mut invalid_host = host(invalid.clone());
        assert!(ApplicationRun::start(invalid.clone(), &mut invalid_host).is_err());
        assert!(!invalid.installation.as_ref().unwrap().is_active());
        assert!(ApplicationRun::start(invalid, &mut invalid_host).is_err());
    }
    #[test]
    fn changed_release_content_rejects_the_original_installation() {
        let mut input = released_input();
        Arc::get_mut(&mut input).unwrap().published_content_id = Some([8; 32]);
        assert!(input.validate_installation().is_err());
    }
}
