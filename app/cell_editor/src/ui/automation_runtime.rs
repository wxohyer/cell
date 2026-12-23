//! Public runtime automation uses the same frozen ApplicationRun and semantic UI driver.
//! No author writer, device event synthesis, private variable or free Host RPC.
#[cfg(not(target_arch = "wasm32"))]
use super::*;
#[cfg(not(target_arch = "wasm32"))]
use crate::automation::{
    BridgeError, Reply, RuntimeAccess, RuntimeInstanceRef, RuntimeIntent, RuntimeOwnerRef,
};
#[cfg(any(test, not(target_arch = "wasm32")))]
use serde_json::{Value, json};
#[cfg(not(target_arch = "wasm32"))]
use std::collections::BTreeSet;

pub(super) fn bounded_start_diagnostic(message: &str) -> String {
    const LIMIT: usize = 4096;
    const SUFFIX: &str = "…（诊断已截断）";
    let mut output = String::new();
    for character in message
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
    {
        if output.len() + character.len_utf8() > LIMIT - SUFFIX.len() {
            output.push_str(SUFFIX);
            return output;
        }
        output.push(character);
    }
    output
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod start_diagnostic_tests {
    use super::*;
    use crate::application_run_control::PreparingRun;
    fn deferred_fixture() -> (
        tempfile::TempDir,
        CellEditor,
        std::sync::Arc<crate::run_compile::PreparedRunInput>,
    ) {
        use super::super::blueprint_tests::{create_asset, fixture, open, settle};
        let (temp, mut app, _) = fixture();
        let ui = create_asset(
            &mut app,
            crate::project_controller::ProjectAssetTemplate::Ui,
        );
        open(&mut app, ui);
        let outcome =
            app.project_controller
                .set_selected_main_entrypoint(&[ProjectBrowserEntryRef {
                    source_id: "project".into(),
                    entry_key: ui.to_string(),
                }]);
        settle(&mut app, Some(outcome));
        let (session, revision, generation) =
            app.project_controller.application_run_source().unwrap();
        let input = pollster::block_on(crate::run_input::resolve_main(
            session.as_ref(),
            revision,
            crate::run_input::RunReadPolicy::ConfirmedAuthor,
            Default::default(),
            Default::default(),
        ))
        .unwrap();
        let prepared = std::sync::Arc::new(
            crate::run_compile::prepare_run(
                std::sync::Arc::new(input),
                &::blueprint::builtin_operation_specs(),
            )
            .unwrap(),
        );
        app.application_run_ui.next_sequence = 1;
        app.application_run_ui.preparing = Some(PreparingRun {
            debug_on_start: false,
            sequence: 1,
            project: prepared.frozen.project,
            session_generation: generation,
            token: Default::default(),
            graph: None,
        });
        app.application_run_ui.deferred_start_input =
            Some(crate::application_run_control::DeferredRunInput {
                sequence: 1,
                input: prepared.clone(),
                retries: 0,
                retry_at: web_time::Instant::now(),
            });
        (temp, app, prepared)
    }
    #[test]
    fn run_regions_public_observation_uses_live_table_without_author_writes_or_retired_access() {
        use super::super::blueprint_tests::settle;
        use cell_id::{IdGeneratorExt, SystemIdGenerator};
        let (_temp, mut app, _) = deferred_fixture();
        app.install_deferred_application_run();
        let (session, revision, generation) =
            app.project_controller.application_run_source().unwrap();
        let history = session.history_state().unwrap();
        let catalog = session.current_catalog().unwrap();
        let asset = app.project_controller.active_ui_asset().unwrap();
        let request = cell_project::ProjectAuthorDocumentRequest {
            project: session.manifest().project_id,
            asset,
            expected_project_revision: revision,
            max_bytes: 32 * 1024 * 1024,
        };
        let author =
            pollster::block_on(session.read_author_document(request.clone(), Default::default()))
                .unwrap();
        let before = app.runtime_observation().unwrap();
        {
            let shared = app.application_run_ui.shared.borrow();
            let live = shared.as_ref().unwrap();
            assert_eq!(
                before["output_window"],
                serde_json::to_value(live.output_window.snapshot()).unwrap()
            );
            assert_eq!(
                before["frozen_source"],
                crate::run_observation::frozen_source(live.run.frozen_input())
            );
            assert_eq!(
                before["diagnostics_total"],
                serde_json::to_value(live.run.observe().diagnostics_total).unwrap()
            );
        }
        let repeated = app.runtime_observation().unwrap();
        assert_eq!(repeated["output_window"], before["output_window"]);
        assert_eq!(repeated["frozen_source"], before["frozen_source"]);
        let run = serde_json::from_value(before["run"].clone()).unwrap();
        let mounted = before["regions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|region| !region["occupant"].is_null())
            .unwrap();
        let name = mounted["name"].as_str().unwrap().to_owned();
        assert_eq!(mounted["run"], before["run"]);
        assert_eq!(mounted["occupant"], before["ui"][0]["owner"]);
        assert_eq!(mounted["available"], false);
        let root = app
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .root_owner();
        {
            let mut shared = app.application_run_ui.shared.borrow_mut();
            let live = shared.as_mut().unwrap();
            live.run
                .session_mut()
                .destroy_owner(root, &mut live.host)
                .unwrap();
            live.host
                .set_region_size(&name, Vec2::new(321., 123.))
                .unwrap();
        }
        let observed = app
            .automation_runtime_intent(
                "region read".into(),
                RuntimeIntent::Observe { run: Some(run) },
            )
            .unwrap();
        assert!(observed["ui"].as_array().unwrap().is_empty());
        assert_eq!(
            observed["regions"].as_array().unwrap().len(),
            before["regions"].as_array().unwrap().len()
        );
        let empty = observed["regions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|region| region["name"] == name)
            .unwrap();
        assert_eq!(empty["run"], observed["run"]);
        assert_eq!(empty["size"], json!({"width":321.,"height":123.}));
        assert_eq!(empty["available"], true);
        assert!(empty["occupant"].is_null() && empty["reserved"].is_null());
        assert!(empty["generation"].as_u64().unwrap() > mounted["generation"].as_u64().unwrap());
        assert_eq!(session.history_state().unwrap(), history);
        assert_eq!(session.current_catalog().unwrap(), catalog);
        assert_eq!(
            pollster::block_on(session.read_author_document(request, Default::default())).unwrap(),
            author
        );
        assert_eq!(
            app.automation_runtime_intent(
                "stale read".into(),
                RuntimeIntent::Observe {
                    run: Some(SystemIdGenerator.generate())
                }
            )
            .unwrap_err()
            .code,
            "stale_run"
        );
        app.application_run_ui.bound_session_generation = Some(generation + 1);
        assert_eq!(
            app.runtime_observation().unwrap_err().code,
            "instance_changed"
        );
        app.application_run_ui.bound_session_generation = Some(generation);

        let outcome = app.project_controller.ui_create_widget("Label", None);
        app.apply_project_outcome(outcome);
        assert!(app.project_controller.has_pending_author_operation());
        assert_eq!(app.runtime_observation().unwrap_err().code, "busy");
        settle(&mut app, None);
        let outcome = app.project_controller.close_project();
        app.apply_project_outcome(outcome);
        assert_eq!(
            app.runtime_observation().unwrap_err().code,
            "instance_changed"
        );
        app.update_application_run(0.);
        let retired = app
            .automation_runtime_intent("retired read".into(), RuntimeIntent::Observe { run: None })
            .unwrap();
        assert!(retired["run"].is_null());
        assert!(retired.get("regions").is_none());
    }
    #[test]
    fn run_start_deferred_busy_keeps_same_arc_and_installs_after_source_unlocks() {
        let (_temp, mut app, prepared) = deferred_fixture();
        app.project_controller.set_external_command_pending(true);
        app.install_deferred_application_run();
        let ready = app
            .application_run_ui
            .deferred_start_input
            .as_ref()
            .unwrap();
        assert!(std::sync::Arc::ptr_eq(&ready.input, &prepared));
        assert_eq!(ready.retries, 1);
        assert!(app.application_run_ui.preparing.is_some());
        assert!(app.application_run_ui.needs_frame());
        assert!(app.application_run_ui.shared.borrow().is_none());
        app.project_controller.set_external_command_pending(false);
        app.application_run_ui
            .deferred_start_input
            .as_mut()
            .unwrap()
            .retry_at = web_time::Instant::now();
        app.install_deferred_application_run();
        assert!(app.application_run_ui.deferred_start_input.is_none());
        assert!(app.application_run_ui.preparing.is_none());
        assert!(app.application_run_ui.shared.borrow().is_some());
        assert!(
            app.application_run_ui
                .automation_start_outcome
                .as_ref()
                .unwrap()
                .1
                .is_ok()
        );
    }
    #[test]
    fn run_start_deferred_source_change_rejects_original_arc_and_stop_retires_it() {
        use super::super::blueprint_tests::{create_asset, settle};
        let (_temp, mut app, _) = deferred_fixture();
        create_asset(
            &mut app,
            crate::project_controller::ProjectAssetTemplate::Ui,
        );
        settle(&mut app, None);
        // Settling author work may leave the original run in its bounded Busy
        // backoff. Make the next attempt due before checking its terminal result.
        if let Some(ready) = app.application_run_ui.deferred_start_input.as_mut() {
            ready.retry_at = web_time::Instant::now();
        }
        app.install_deferred_application_run();
        assert!(app.application_run_ui.deferred_start_input.is_none());
        assert!(app.application_run_ui.preparing.is_none());
        assert!(app.application_run_ui.shared.borrow().is_none());
        let error = app
            .application_run_ui
            .automation_start_outcome
            .as_ref()
            .unwrap()
            .1
            .as_ref()
            .unwrap_err();
        assert!(error.contains("准备期间作者版本或会话已变化"), "{error}");
        let (_temp, mut app, _) = deferred_fixture();
        app.stop_application_run();
        assert!(app.application_run_ui.deferred_start_input.is_none());
        assert!(app.application_run_ui.preparing.is_none());
        app.install_deferred_application_run();
        assert!(app.application_run_ui.shared.borrow().is_none());
    }
    #[test]
    fn run_start_diagnostic_is_bounded_at_unicode_boundaries() {
        let value = bounded_start_diagnostic(&"具体错误👩‍💻".repeat(2048));
        assert!(value.len() <= 4096);
        assert!(value.contains("具体错误"));
        assert!(value.ends_with("…（诊断已截断）"));
        assert_eq!(
            bounded_start_diagnostic("missing graph\0\x1b"),
            "missing graph"
        );
    }
    #[test]
    fn run_start_diagnostic_async_failure_updates_existing_gui_and_outcome_once() {
        let (_temp, mut app, _) = super::super::blueprint_tests::fixture();
        let (session, _, generation) = app.project_controller.application_run_source().unwrap();
        app.application_run_ui.next_sequence = 1;
        app.application_run_ui.preparing = Some(PreparingRun {
            debug_on_start: false,
            sequence: 1,
            project: session.manifest().project_id,
            session_generation: generation,
            token: Default::default(),
            graph: None,
        });
        let (sender, receiver) = std::sync::mpsc::channel();
        app.application_run_ui
            .tasks
            .set_completion_waker(Some(std::sync::Arc::new(move || {
                let _ = sender.send(());
            })));
        app.application_run_ui
            .tasks
            .dispatch(|| async { (1, Err("compiler cannot resolve the declared graph".into())) })
            .unwrap();
        receiver
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        app.update_application_run(0.0);
        assert!(app.application_run_ui.preparing.is_none());
        assert!(app.application_run_ui.shared.borrow().is_none());
        assert_eq!(
            app.application_run_ui
                .automation_start_outcome
                .as_ref()
                .unwrap()
                .1
                .as_ref()
                .unwrap_err(),
            "compiler cannot resolve the declared graph"
        );
        let displayed = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.workbench, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .chrome()
                    .status_left
                    .clone()
            })
            .unwrap();
        assert_eq!(
            displayed,
            "项目运行准备失败：compiler cannot resolve the declared graph"
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn runtime_error(_error: impl std::fmt::Display) -> BridgeError {
    // Host/domain errors can contain user supplied text. Never serialize those payloads outward.
    BridgeError::new(
        "runtime_rejected",
        "runtime operation rejected; inspect editor diagnostics",
    )
}
#[cfg(any(test, not(target_arch = "wasm32")))]
fn property_value(value: ::blueprint::Value) -> Value {
    match value {
        ::blueprint::Value::Int(value) => json!({"kind":"integer","value":value}),
        ::blueprint::Value::Float(value) if value.is_finite() => {
            json!({"kind":"number","value":value})
        }
        ::blueprint::Value::Bool(value) => json!({"kind":"boolean","value":value}),
        ::blueprint::Value::Color(value) if value.iter().all(|v| v.is_finite()) => {
            json!({"kind":"color","value":value})
        }
        ::blueprint::Value::Vector(value) if value.iter().all(|v| v.is_finite()) => {
            json!({"kind":"vector","value":value})
        }
        ::blueprint::Value::None => json!({"kind":"null"}),
        // Values may be derived from protected input. A public export alone is not a sensitivity policy.
        ::blueprint::Value::Str(_) | ::blueprint::Value::Text(_) | ::blueprint::Value::Name(_) => {
            json!({"kind":"text","redacted":true})
        }
        _ => json!({"redacted":true}),
    }
}
#[cfg(not(target_arch = "wasm32"))]
impl CellEditor {
    pub(super) fn automation_runtime_access(&self) -> Option<RuntimeAccess> {
        let shared = self.application_run_ui.shared.borrow();
        let live = shared.as_ref()?;
        Some(RuntimeAccess {
            run: live.run.observe().run,
            assets: live
                .run
                .frozen_input()
                .assets
                .keys()
                .map(|key| key.asset)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
        })
    }
    /// Current Principal and Head check. Called for every control/read/action, including deferred Start completion.
    fn authorize_runtime_observation(&self) -> Result<(), BridgeError> {
        let shared = self.application_run_ui.shared.borrow();
        let live = shared
            .as_ref()
            .ok_or_else(|| BridgeError::new("not_found", "no installed application run"))?;
        if self.application_run_ui.bound_session_generation
            != Some(self.project_controller.application_session_generation())
        {
            return Err(BridgeError::new(
                "instance_changed",
                "run belongs to a retired project session",
            ));
        }
        if self.project_controller.has_pending_author_operation() {
            return Err(BridgeError::new("busy", "author operation is active"));
        }
        let (session, revision, _) = self
            .project_controller
            .application_run_source()
            .map_err(runtime_error)?;
        if session.manifest().project_id != live.run.frozen_input().project {
            return Err(BridgeError::new(
                "instance_changed",
                "run project has retired",
            ));
        }
        let assets = live
            .run
            .frozen_input()
            .assets
            .keys()
            .map(|key| key.asset)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        if assets.is_empty() || assets.len() > 4096 {
            return Err(BridgeError::new(
                "budget_exceeded",
                "runtime authorization closure exceeds limit",
            ));
        }
        session
            .authorize_asset_views(live.run.frozen_input().project, &assets, revision)
            .map_err(BridgeError::from)
    }
    fn runtime_observation(&self) -> Reply {
        self.authorize_runtime_observation()?;
        let shared = self.application_run_ui.shared.borrow();
        let live = shared
            .as_ref()
            .ok_or_else(|| BridgeError::new("not_found", "run retired"))?;
        let observation = live.run.observe();
        let owners=live.run.session().observe_owners().into_iter().map(|owner|json!({
            "handle":RuntimeOwnerRef::from(owner.handle),"kind":format!("{:?}",owner.kind).to_lowercase(),
            "state":format!("{:?}",owner.state).to_lowercase(),"parent":owner.parent.map(RuntimeOwnerRef::from),
            "instances":owner.instances.into_iter().map(RuntimeInstanceRef::from).collect::<Vec<_>>()
        })).collect::<Vec<_>>();
        let instances=live.run.session().observe_owners().into_iter().flat_map(|owner|owner.instances).map(|handle| {
            let instance=live.run.session().observe_instance(handle).map_err(runtime_error)?;
            Ok(json!({"handle":RuntimeInstanceRef::from(handle),"source":{"project":db::ProjectId::from_raw(instance.source.project),"asset":db::AssetId::from_raw(instance.source.resource),"definition":instance.source.definition},"owner_state":format!("{:?}",instance.owner_state).to_lowercase(),"faulted":instance.faulted,"tasks":instance.tasks,"waiting":instance.waiting,"queued_events":instance.queued_events}))
        }).collect::<Result<Vec<_>,BridgeError>>()?;
        let ui=live.host.renderables().into_iter().map(|entry|json!({"owner":RuntimeOwnerRef::from(entry.owner),"asset":entry.asset.asset,"root":entry.root,"region":entry.region,"mount_generation":entry.mount_generation})).collect::<Vec<_>>();
        let regions = live.host.observe_regions(observation.run).map_err(runtime_error)?
            .into_iter().map(|region| json!({
                "run":region.run,"name":region.name,"generation":region.generation,
                "size":{"width":region.size.x,"height":region.size.y},
                "available":region.available,"occupant":region.occupant.map(RuntimeOwnerRef::from),
                "reserved":region.reserved.map(RuntimeOwnerRef::from),
            })).collect::<Vec<_>>();
        Ok(
            json!({"run":observation.run,"state":format!("{:?}",observation.state).to_lowercase(),"source_stale":observation.source_stale,"active_seconds":observation.active_time.as_secs_f64(),"owners":owners,"instances":instances,"ui":ui,"regions":regions,"audio":live.host.scene_host.observe_audio(),"public_number_access":live.host.public_number_snapshot(observation.run, observation.state).map(|s| json!({"run":s.run,"grant_generation":s.generation,"read_enabled":s.read_enabled,"write_enabled":s.write_enabled})),"scene_animator_access":live.host.scene_animator_snapshot(observation.run, observation.state).map(|s| json!({"run":s.run,"grant_generation":s.generation,"read_enabled":s.read_enabled,"seek_enabled":s.seek_enabled})),"ui_value_access":live.host.ui_value_snapshot(observation.run, observation.state).map(|snapshot| json!({"run":snapshot.run,"grant_generation":snapshot.generation,"enabled":snapshot.enabled})),"library_diagnostics":{"grant_generation":live.host.diagnostic_grant_generation(),"enabled":live.host.diagnostic_enabled() && matches!(observation.state,cell_runtime::RunState::Running | cell_runtime::RunState::Paused)},"tasks":observation.tasks,"waiting":observation.waiting,"service_waits":observation.service_waits,"queued_events":observation.queued_events,"faulted_instances":observation.faulted_instances,"output_window":live.output_window.snapshot(),"frozen_source":crate::run_observation::frozen_source(live.run.frozen_input()),"host_diagnostic_present":self.application_run_ui.visible_diagnostic.is_some(),"post_stop_observe_supported":false,"diagnostics_total":observation.diagnostics_total,"diagnostics":observation.diagnostics.iter().map(crate::run_observation::gui_diagnostic_value).collect::<Vec<_>>(),"author_history_changed":false}),
        )
    }
    pub(super) fn automation_runtime_poll(&self, sequence: u64) -> Reply {
        if self.application_run_ui.next_sequence != sequence {
            return Err(BridgeError::new(
                "stale_run",
                "run preparation sequence retired",
            ));
        }
        if let Some((completed, result)) = &self.application_run_ui.automation_start_outcome
            && *completed == sequence
        {
            result.as_ref().map_err(|_| {
                BridgeError::new(
                    "run_start_failed",
                    "run preparation or installation failed; inspect editor diagnostics",
                )
            })?;
            return self.runtime_observation();
        }
        if self
            .application_run_ui
            .preparing
            .as_ref()
            .is_some_and(|pending| pending.sequence == sequence)
        {
            return Ok(json!({"runtime_pending":true,"sequence":sequence}));
        }
        Err(BridgeError::new(
            "run_start_cancelled",
            "original run preparation was cancelled",
        ))
    }
    pub(super) fn automation_runtime_intent(
        &mut self,
        _operation: String,
        intent: RuntimeIntent,
    ) -> Reply {
        intent.validate()?;
        if matches!(intent, RuntimeIntent::HeadlessGraphTrial { .. }) {
            return Err(BridgeError::unsupported(
                "graph trial is an explicit windowless Host capability",
            ));
        }
        if let RuntimeIntent::CancelStart { sequence } = intent {
            if self
                .application_run_ui
                .preparing
                .as_ref()
                .is_none_or(|pending| pending.sequence != sequence)
            {
                return Err(BridgeError::new(
                    "stale_run",
                    "the exact preparation sequence has retired",
                ));
            }
            self.stop_application_run();
            return Ok(
                json!({"sequence":sequence,"cancel_requested":true,"author_history_changed":false}),
            );
        }
        if let RuntimeIntent::TestUi {
            asset,
            expected_revision,
        } = intent
        {
            let (_, actual, _) = self
                .project_controller
                .application_run_source()
                .map_err(runtime_error)?;
            if actual != expected_revision {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "UI test baseline changed",
                ));
            }
            self.start_application_ui_test(asset)
                .map_err(runtime_error)?;
            return Ok(
                json!({"runtime_pending":true,"sequence":self.application_run_ui.next_sequence}),
            );
        }
        if let RuntimeIntent::Start {
            expected_revision,
            debug,
        } = intent
        {
            let (_, actual, _) = self
                .project_controller
                .application_run_source()
                .map_err(runtime_error)?;
            if actual != expected_revision {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "start baseline changed",
                ));
            }
            self.start_application_run_with_debug(debug)
                .map_err(runtime_error)?;
            return Ok(
                json!({"runtime_pending":true,"sequence":self.application_run_ui.next_sequence}),
            );
        }
        if matches!(intent, RuntimeIntent::Observe { run: None })
            && self.application_run_ui.shared.borrow().is_none()
        {
            return Ok(
                json!({"run":null,"state":if self.application_run_ui.preparing.is_some(){"preparing"}else{"stopped"},"preparation":self.application_run_ui.preparing.as_ref().map(|pending|json!({"sequence":pending.sequence})),"author_history_changed":false}),
            );
        }
        self.authorize_runtime_observation()?;
        let current = self
            .automation_runtime_access()
            .ok_or_else(|| BridgeError::new("not_found", "no run"))?
            .run;
        if intent.run().is_some_and(|expected| expected != current) {
            return Err(BridgeError::new("stale_run", "exact requested run retired"));
        }
        match intent {
            RuntimeIntent::Debug { control } => self.automation_debug_intent(_operation, control),
            RuntimeIntent::HeadlessGraphTrial { .. }
            | RuntimeIntent::CancelStart { .. }
            | RuntimeIntent::Start { .. }
            | RuntimeIntent::TestUi { .. } => unreachable!(),
            RuntimeIntent::Pause { .. } => {
                self.pause_application_run().map_err(runtime_error)?;
                self.runtime_observation()
            }
            RuntimeIntent::Resume { .. } => {
                self.resume_application_run().map_err(runtime_error)?;
                self.runtime_observation()
            }
            RuntimeIntent::Stop { .. } => {
                self.stop_application_run();
                Ok(json!({"run":current,"state":"stopped","author_history_changed":false}))
            }
            RuntimeIntent::RevokeDiagnostics {
                run,
                expected_grant_generation,
            } => {
                self.revoke_application_library_diagnostics(run, expected_grant_generation)
                    .map_err(runtime_error)?;
                Ok(
                    json!({"run":run,"diagnostic_grant_generation":expected_grant_generation.saturating_add(1),"revoked":true,"author_history_changed":false}),
                )
            }
            RuntimeIntent::RevokeUiValue {
                run,
                expected_grant_generation,
            } => {
                self.revoke_application_ui_value(run, expected_grant_generation)
                    .map_err(runtime_error)?;
                self.runtime_observation()
            }
            RuntimeIntent::RevokeSceneAnimator {
                run,
                expected_grant_generation,
                access,
            } => {
                let access = match access {
                    cell_editor_protocol::wire_types::SceneAnimatorAccess::Read => {
                        cell_player::application_runtime_host::SceneAnimatorAccess::Read
                    }
                    cell_editor_protocol::wire_types::SceneAnimatorAccess::Seek => {
                        cell_player::application_runtime_host::SceneAnimatorAccess::Seek
                    }
                };
                self.revoke_application_scene_animator(run, expected_grant_generation, access)
                    .map_err(runtime_error)?;
                self.runtime_observation()
            }
            RuntimeIntent::RevokePublicNumber {
                run,
                expected_grant_generation,
                access,
            } => {
                let access = match access {
                    cell_editor_protocol::wire_types::PublicNumberAccess::Read => {
                        cell_player::application_runtime_host::PublicNumberAccess::Read
                    }
                    cell_editor_protocol::wire_types::PublicNumberAccess::Write => {
                        cell_player::application_runtime_host::PublicNumberAccess::Write
                    }
                };
                self.revoke_application_public_number(run, expected_grant_generation, access)
                    .map_err(runtime_error)?;
                self.runtime_observation()
            }
            RuntimeIntent::Observe { .. } => self.runtime_observation(),
            RuntimeIntent::Interfaces { instance } => {
                let shared = self.application_run_ui.shared.borrow();
                let live = shared
                    .as_ref()
                    .ok_or_else(|| BridgeError::new("stale_run", "run retired"))?;
                let interfaces = live
                    .run
                    .session()
                    .observe_public_interfaces(instance.into())
                    .map_err(runtime_error)?;
                let values=interfaces.into_iter().map(|item|json!({"signature":item.signature,"definition_source":item.definition_source.map(crate::automation::debug_output::definition),"endpoint_source":item.endpoint_source.map(crate::automation::debug_output::resource),"binding_owner":item.binding_owner.map(|site|json!({"project":db::ProjectId::from_raw(site.project),"asset":db::AssetId::from_raw(site.asset),"slot":site.slot})),"property":item.property.map(property_value)})).collect::<Vec<_>>();
                Ok(
                    json!({"instance":instance,"interfaces":values,"private_variables_available":false}),
                )
            }
            RuntimeIntent::UiObserve { owner } => self.automation_runtime_ui_observe(owner),
            RuntimeIntent::UiPerform {
                owner,
                expected_generation,
                target,
                action,
            } => self.automation_runtime_ui_perform(owner, expected_generation, target, action),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn automation_action(
    action: crate::runtime_ui_host::RuntimeUiAutomationActionKind,
) -> &'static str {
    use crate::runtime_ui_host::RuntimeUiAutomationActionKind as Kind;
    match action {
        Kind::Focus => "focus",
        Kind::Activate => "activate",
        Kind::SetText => "set_text",
        Kind::Submit => "submit",
        Kind::Toggle => "toggle",
        Kind::SetValue => "set_value",
        Kind::ScrollIntoView => "scroll_into_view",
        Kind::PointerDrag => "pointer_drag",
        Kind::PointerWheel => "pointer_wheel",
    }
}
impl super::CellEditor {
    pub(super) fn runtime_modal_blocks_input(&self) -> bool {
        self.declarative
            .runtime()
            .scene()
            .overlay_manager()
            .entries()
            .iter()
            .any(|entry| {
                (entry.focus_scope && entry.owner != self.ids.ui_test_layer)
                    || entry.pointer_policy == eui::OverlayPointerPolicy::BlockAll
            })
    }
}
#[cfg(not(target_arch = "wasm32"))]
impl CellEditor {
    fn runtime_overlay_blocks_target(
        &self,
        bounds: math::Rect,
        clip: math::Rect,
        offset: math::Vec2,
    ) -> bool {
        let min = math::Vec2::new(bounds.min.x.max(clip.min.x), bounds.min.y.max(clip.min.y));
        let max = math::Vec2::new(bounds.max.x.min(clip.max.x), bounds.max.y.min(clip.max.y));
        let position = (min + max) * 0.5 + offset;
        self.declarative
            .runtime()
            .scene()
            .overlay_manager()
            .topmost_blocking(position)
            .is_some_and(|entry| Some(entry.owner) != self.application_run_ui.ui_test_window)
    }
    fn automation_runtime_ui_observe(&self, owner: RuntimeOwnerRef) -> Reply {
        use crate::automation::RuntimeObjectRef;
        let shared = self.application_run_ui.shared.borrow();
        let live = shared
            .as_ref()
            .ok_or_else(|| BridgeError::new("stale_run", "run retired"))?;
        live.run
            .session()
            .validate_handle(::blueprint::RuntimeHandle::Owner(owner.into()))
            .map_err(runtime_error)?;
        let observation = live
            .host
            .observe_automation(owner.into())
            .map_err(runtime_error)?;
        let blocked = observation.interaction_blocked
            || !live.surface_visible
            || !live.window_focused
            || live.run.observe().state != cell_runtime::RunState::Running
            || self.runtime_modal_blocks_input();
        let offset = live
            .host
            .renderables()
            .into_iter()
            .find(|entry| entry.region == observation.region)
            .and_then(|entry| live.regions.get(&entry.owner))
            .map(|rect| rect.min)
            .unwrap_or(live.bounds.min);
        let nodes=observation.nodes.into_iter().map(|node|{
            let target=RuntimeObjectRef::from_ui(node.object)?;
            let parent=node.parent.map(RuntimeObjectRef::from_ui).transpose()?;
            let actions = if blocked || !node.enabled {
                vec![]
            } else if !node.visible || self.runtime_overlay_blocks_target(node.bounds, node.clip, offset) {
                node.actions
                    .into_iter()
                    .filter(|kind| matches!(kind, crate::runtime_ui_host::RuntimeUiAutomationActionKind::ScrollIntoView))
                    .map(automation_action)
                    .collect::<Vec<_>>()
            } else {
                node.actions.into_iter().map(automation_action).collect::<Vec<_>>()
            };
            let value=if node.sensitive {Value::Null}else {match node.value {Some(eui::UiValue::Text(text))=>json!({"kind":"text","value":text}),Some(eui::UiValue::Bool(value))=>json!({"kind":"boolean","value":value}),Some(eui::UiValue::Number(value))=>json!({"kind":"number","value":value}),Some(eui::UiValue::Range{start,end})=>json!({"kind":"range","start":start,"end":end}),None=>Value::Null}};
            Ok(json!({"source":node.source,"target":target,"input_generation":node.input_generation,"parent":parent,"tag":node.tag,"name":node.name,"label":node.label,"value":value,"sensitive":node.sensitive,"visible":node.visible&&live.surface_visible,"enabled":node.enabled,"focused":node.focused,"bounds":{"x":node.bounds.min.x,"y":node.bounds.min.y,"width":node.bounds.width(),"height":node.bounds.height()},"clip":{"x":node.clip.min.x,"y":node.clip.min.y,"width":node.clip.width(),"height":node.clip.height()},"actions":actions}))
        }).collect::<Result<Vec<_>,BridgeError>>()?;
        Ok(
            json!({"owner":owner,"asset":observation.asset.asset,"generation":observation.generation,"region":observation.region,"region_generation":observation.region_generation,"viewport":{"width":observation.viewport.x,"height":observation.viewport.y},"interaction_blocked":blocked,"nodes":nodes,"private_widget_ids_available":false}),
        )
    }
    fn automation_runtime_ui_perform(
        &mut self,
        owner: RuntimeOwnerRef,
        generation: String,
        target: crate::automation::RuntimeObjectRef,
        action: crate::automation::RuntimeUiAction,
    ) -> Reply {
        use crate::{
            automation::{RuntimeUiAction, RuntimeUiScalar},
            runtime_ui_host::{RuntimeUiAutomationAction, RuntimeUiHostTarget},
        };
        if self.runtime_modal_blocks_input() {
            return Err(BridgeError::new(
                "interaction_blocked",
                "a Workbench overlay owns input",
            ));
        }
        if matches!(action, RuntimeUiAction::Focus)
            && self.current_live_gate() != crate::application_run_control::AuthorStartGate::Ready
        {
            return Err(BridgeError::new(
                "author_draft_active",
                "confirm or cancel author input before moving runtime focus",
            ));
        }
        let view = self
            .application_run_ui
            .view
            .ok_or_else(|| BridgeError::new("not_found", "run surface is unavailable"))?;
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let live = shared
            .as_mut()
            .ok_or_else(|| BridgeError::new("stale_run", "run retired"))?;
        if !live.authorized
            || !live.surface_visible
            || !live.window_focused
            || live.run.observe().state != cell_runtime::RunState::Running
        {
            return Err(BridgeError::new(
                "interaction_blocked",
                "run UI is paused, hidden or unfocused",
            ));
        }
        let handle = target.handle();
        live.run
            .session()
            .validate_handle(::blueprint::RuntimeHandle::Object(handle))
            .map_err(runtime_error)?;
        let observation = live
            .host
            .observe_automation(owner.into())
            .map_err(runtime_error)?;
        let node = observation
            .nodes
            .iter()
            .find(|node| node.object == handle)
            .ok_or_else(|| {
                BridgeError::new(
                    "invalid_handle",
                    "object was not found in the exact owner observation",
                )
            })?;
        let offset = live
            .host
            .renderables()
            .into_iter()
            .find(|entry| entry.region == observation.region)
            .and_then(|entry| live.regions.get(&entry.owner))
            .map(|rect| rect.min)
            .unwrap_or(live.bounds.min);
        if self.runtime_overlay_blocks_target(node.bounds, node.clip, offset) {
            return Err(BridgeError::new(
                "interaction_blocked",
                "a Workbench overlay covers this target",
            ));
        }
        let target_generation = node.input_generation.clone();
        let owner_generation = observation.generation.clone();
        let target_lease = generation == target_generation;
        if !target_lease && generation != owner_generation {
            return Err(BridgeError::new(
                "stale_observation",
                "UI observation lease retired; observe again",
            ));
        }
        if (!node.visible && !matches!(action, RuntimeUiAction::ScrollIntoView)) || !node.enabled {
            return Err(BridgeError::new(
                "interaction_blocked",
                "target is hidden or disabled",
            ));
        }
        let wanted = match &action {
            RuntimeUiAction::Focus => "focus",
            RuntimeUiAction::Activate => "activate",
            RuntimeUiAction::SetText { .. } => "set_text",
            RuntimeUiAction::Submit => "submit",
            RuntimeUiAction::Toggle => "toggle",
            RuntimeUiAction::SetValue { .. } => "set_value",
            RuntimeUiAction::ScrollIntoView => "scroll_into_view",
            RuntimeUiAction::PointerDrag { .. } => "pointer_drag",
            RuntimeUiAction::PointerWheel { .. } => "pointer_wheel",
        };
        if !node
            .actions
            .iter()
            .copied()
            .any(|kind| automation_action(kind) == wanted)
        {
            return Err(BridgeError::unsupported(
                "target does not declare the requested semantic action",
            ));
        }
        // Indexing the outer scene reads ApplicationRunSurface's shared state.
        // Release its borrow before asking the scene to move focus.
        drop(shared);
        if matches!(action, RuntimeUiAction::Focus)
            && !self
                .declarative
                .runtime_mut()
                .scene_mut()
                .request_focus_silent(view)
        {
            return Err(BridgeError::new(
                "interaction_blocked",
                "outer run surface cannot receive focus",
            ));
        }
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let live = shared
            .as_mut()
            .ok_or_else(|| BridgeError::new("stale_run", "run retired"))?;
        // Keep the original full object and mount observation across reacquisition.
        live.run
            .session()
            .validate_handle(::blueprint::RuntimeHandle::Object(handle))
            .map_err(runtime_error)?;
        let reacquired = live
            .host
            .observe_automation(owner.into())
            .map_err(runtime_error)?;
        let same_lease = if target_lease {
            reacquired
                .nodes
                .iter()
                .any(|node| node.object == handle && node.input_generation == target_generation)
        } else {
            reacquired.generation == owner_generation
        };
        if !same_lease {
            return Err(BridgeError::new(
                "stale_observation",
                "UI observation lease retired; observe again",
            ));
        }
        let host_action = match action {
            RuntimeUiAction::ScrollIntoView => RuntimeUiAutomationAction::ScrollIntoView,
            RuntimeUiAction::PointerWheel { position, delta } => {
                RuntimeUiAutomationAction::PointerWheel { position, delta }
            }
            RuntimeUiAction::PointerDrag {
                from,
                to,
                button,
                steps,
            } => RuntimeUiAutomationAction::PointerDrag {
                from,
                to,
                button: match button {
                    crate::automation::RuntimePointerButton::Primary => eui::PointerButton::Primary,
                    crate::automation::RuntimePointerButton::Secondary => {
                        eui::PointerButton::Secondary
                    }
                    crate::automation::RuntimePointerButton::Middle => eui::PointerButton::Middle,
                },
                steps,
            },
            RuntimeUiAction::Focus => {
                if let Some(previous) = live.focused.filter(|previous| *previous != owner.into()) {
                    live.host.blur_owner(previous).map_err(runtime_error)?;
                }
                live.host
                    .driver_mut(owner.into())
                    .map_err(runtime_error)?
                    .set_host_focus(true)
                    .map_err(runtime_error)?;
                live.focused = Some(owner.into());
                RuntimeUiAutomationAction::Focus
            }
            action => {
                if live.focused != Some(owner.into())
                    || self.declarative.runtime().scene().focused_widget() != Some(view)
                {
                    return Err(BridgeError::new(
                        "not_focused",
                        "focus this observed target, then reobserve before input",
                    ));
                }
                match action {
                    RuntimeUiAction::Activate => RuntimeUiAutomationAction::Activate,
                    RuntimeUiAction::SetText { value } => RuntimeUiAutomationAction::SetText(value),
                    RuntimeUiAction::Submit => RuntimeUiAutomationAction::Submit,
                    RuntimeUiAction::Toggle => RuntimeUiAutomationAction::Toggle,
                    RuntimeUiAction::SetValue { value } => {
                        RuntimeUiAutomationAction::SetValue(match value {
                            RuntimeUiScalar::Boolean(value) => eui::UiValue::Bool(value),
                            RuntimeUiScalar::Integer(value) => eui::UiValue::Number(value as f64),
                            RuntimeUiScalar::Number(value) => eui::UiValue::Number(value),
                        })
                    }
                    RuntimeUiAction::Focus
                    | RuntimeUiAction::ScrollIntoView
                    | RuntimeUiAction::PointerDrag { .. }
                    | RuntimeUiAction::PointerWheel { .. } => unreachable!(),
                }
            }
        };
        let current = live
            .host
            .observe_automation(owner.into())
            .map_err(runtime_error)?;
        let host_target = RuntimeUiHostTarget {
            object: handle,
            generation: if target_lease {
                current
                    .nodes
                    .iter()
                    .find(|node| node.object == handle)
                    .ok_or_else(|| {
                        BridgeError::new("invalid_handle", "target retired during focus")
                    })?
                    .input_generation
                    .clone()
            } else {
                current.generation
            },
        };
        // Formal semantic driver updates runtime model and queues the same Host events as GUI input.
        let _frame = live
            .host
            .perform_automation(live.run.session_mut(), &host_target, host_action)
            .map_err(runtime_error)?;
        live.flush_input = true;
        let after = live
            .host
            .observe_automation(owner.into())
            .map_err(runtime_error)?;
        Ok(
            json!({"accepted":true,"owner":owner,"target":target,"generation":after.generation,"author_history_changed":false,"event_effects":"queued for the shared runtime scheduler; observe run state separately"}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_property_values_never_expose_unmarked_text_or_opaque_objects() {
        for value in [
            ::blueprint::Value::Str("not-a-real-password".into()),
            ::blueprint::Value::Text("not-a-real-password".into()),
            ::blueprint::Value::Name("not-a-real-password".into()),
            ::blueprint::Value::Object("not-a-real-password".into()),
        ] {
            let encoded = property_value(value).to_string();
            assert!(!encoded.contains("not-a-real-password"));
            assert!(encoded.contains("redacted"));
        }
        assert_eq!(property_value(::blueprint::Value::Float(2.5))["value"], 2.5);
        assert_eq!(
            property_value(::blueprint::Value::Bool(true))["value"],
            true
        );
        assert_eq!(property_value(::blueprint::Value::None)["kind"], "null");
    }
}
