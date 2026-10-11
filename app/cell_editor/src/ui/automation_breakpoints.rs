//! Personal breakpoint automation shares the Controller service used by GUI.
#[cfg(all(unix, not(target_arch = "wasm32")))]
use super::CellEditor;

#[cfg(all(unix, not(target_arch = "wasm32")))]
impl CellEditor {
    pub(super) fn automation_breakpoint_intent(
        &mut self,
        intent: crate::automation::BreakpointIntent,
    ) -> crate::automation::Reply {
        use crate::automation::{BreakpointIntent, BridgeError};
        use serde_json::json;

        let project = self.project_controller.current_project_id();
        let session_generation = self.project_controller.automation_generation();
        intent.validate_host(project, session_generation)?;
        let readonly = matches!(&intent, BreakpointIntent::List { .. });
        if !readonly
            && !std::env::var("CELL_EDITOR_AUTOMATION_WRITE").is_ok_and(|value| value == "1")
        {
            return Err(BridgeError::new(
                "permission_denied",
                "personal breakpoint writes require explicit Host opt-in",
            ));
        }
        let configuration = self
            .project_controller
            .breakpoint_configuration()
            .map_err(|message| BridgeError::new("breakpoint_unavailable", message))?;
        if Some(configuration.project()) != project {
            return Err(BridgeError::new(
                "instance_changed",
                "breakpoint configuration belongs to another project",
            ));
        }
        let expected = match &intent {
            BreakpointIntent::List {
                expected_config_generation,
                ..
            } => *expected_config_generation,
            BreakpointIntent::Set {
                expected_config_generation,
                ..
            }
            | BreakpointIntent::Remove {
                expected_config_generation,
                ..
            }
            | BreakpointIntent::Clear {
                expected_config_generation,
                ..
            } => Some(*expected_config_generation),
        };
        if expected.is_some_and(|expected| expected != configuration.generation()) {
            return Err(BridgeError::new(
                "stale_config_generation",
                "personal breakpoint configuration changed; list again before submitting",
            ));
        }
        if let BreakpointIntent::List {
            project,
            offset,
            limit,
            ..
        } = &intent
        {
            let page = configuration
                .page(*project, configuration.generation(), *offset, *limit)
                .map_err(|error| BridgeError::new("invalid_request", error.to_string()))?;
            let bindings = self.breakpoint_binding.bindings.as_ref();
            // Link each report to the complete identity already returned in this page.
            // Missing records are unknown, not an assertion that a source is unbound.
            let page_bindings = page
                .records
                .iter()
                .enumerate()
                .map(|(record_index, desired)| {
                    let reported = bindings.and_then(|bindings| {
                        bindings
                            .records
                            .iter()
                            .find(|record| record.target == desired.target)
                    });
                    json!({
                        "record_index":record_index,
                        "reported_enabled":reported.map(|record|record.enabled),
                        "bound_source_count":reported.map(|record|record.bound_sources.len()),
                        "unbound_source_count":reported.map(|record|record.unbound_sources.len())
                    })
                })
                .collect::<Vec<_>>();
            let persistence = self.automation_breakpoint_persistence();
            let reply = json!({
                "project":page.project,
                "session_generation":session_generation,
                "config_generation":page.generation,
                "total":page.total,"offset":page.offset,"next_offset":page.next_offset,
                "records":page.records,
                "persistence_state":persistence["phase"],
                "persistence":persistence,
                "runtime_binding":{
                    "desired_config_generation":page.generation,
                    "reported_config_generation":bindings.map(|bindings|bindings.generation),
                    "matches_desired_generation":bindings.map(|bindings|bindings.generation == page.generation),
                    "reported_record_count":bindings.map(|bindings|bindings.records.len()),
                    "installation_state":"unconfirmed",
                    "error":self.breakpoint_binding.error.as_deref(),
                    "page_records":page_bindings
                }
            });
            crate::automation::protocol::encode_bounded(
                &reply,
                crate::debug_breakpoints::MAX_PAGE_BYTES,
            )?;
            return Ok(reply);
        }
        let change = match intent {
            BreakpointIntent::Set {
                expected_config_generation,
                record,
                ..
            } => self
                .project_controller
                .set_breakpoint(expected_config_generation, record.into()),
            BreakpointIntent::Remove {
                expected_config_generation,
                target,
                ..
            } => self
                .project_controller
                .remove_breakpoint(expected_config_generation, target.into()),
            BreakpointIntent::Clear {
                project,
                expected_config_generation,
                ..
            } => self
                .project_controller
                .clear_breakpoints(project, expected_config_generation),
            BreakpointIntent::List { .. } => unreachable!("list returned before mutation"),
        }
        .map_err(|message| BridgeError::new("breakpoint_rejected", message))?;
        let persistence = self.automation_breakpoint_persistence();
        Ok(json!({
            "project":project,"session_generation":session_generation,
            "accepted":true,"changed":change.changed,"config_generation":change.generation,
            "persistence_state":persistence["phase"],
            "persistence":persistence
        }))
    }

    fn automation_breakpoint_persistence(&self) -> serde_json::Value {
        use crate::project_controller::BreakpointPersistencePhase;
        let status = self.project_controller.breakpoint_persistence_status();
        let phase = match status.phase {
            BreakpointPersistencePhase::Closed => "closed",
            BreakpointPersistencePhase::Loading => "loading",
            BreakpointPersistencePhase::Ready => "ready",
            BreakpointPersistencePhase::Dirty => "dirty",
            BreakpointPersistencePhase::Saving => "saving",
            BreakpointPersistencePhase::Error => "error",
        };
        serde_json::json!({
            "project":status.project,
            "session_generation":status.session_generation,
            "phase":phase,
            "generation":status.generation,
            "saved_generation":status.saved_generation,
            "writer_generation":status.writer_generation,
            "error":status.error
        })
    }
}
