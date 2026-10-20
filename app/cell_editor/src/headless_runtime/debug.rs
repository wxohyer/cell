//! Thin controls/projections over the sole retained Runtime debugger.
use super::*;
use crate::automation::{DebugIntent, DebugLease, debug_output};
impl HeadlessRuntime {
    pub(super) fn debug(&mut self, intent: DebugIntent) -> Reply {
        intent.validate()?;
        let live = self
            .live
            .as_mut()
            .ok_or_else(|| BridgeError::new("stale_run", "Run retired"))?;
        if intent.run() != live.run.observe().run {
            return Err(BridgeError::new("stale_run", "debug Run retired"));
        }
        if intent.lease().is_some_and(|lease| {
            lease.host_generation != self.sequence && lease.host_generation != 0
        }) {
            return Err(BridgeError::new(
                "invalid_handle",
                "debug Host lease retired",
            ));
        }
        let result = match intent {
            DebugIntent::AuthorizeReadback {
                host_generation, ..
            } => {
                if host_generation.is_some_and(|generation| generation != self.sequence) {
                    return Err(BridgeError::new(
                        "invalid_handle",
                        "debug Host generation retired",
                    ));
                }
                json!({"authorized":true,"host_generation":self.sequence})
            }
            DebugIntent::Targets { limit, .. } => json!({"run":live.run.observe().run,
                "tasks":live.run.session().debug_targets(limit).map_err(rejected)?.into_iter().map(debug_output::target).collect::<Vec<_>>(),
                "lease":live.run.session().debug_selection().map(DebugLease::from),"author_history_changed":false}),
            DebugIntent::Pause { task } => {
                if self.debug_install.is_some() {
                    return Err(BridgeError::new(
                        "busy",
                        "original debug installation pending",
                    ));
                }
                let lease = live
                    .run
                    .session_mut()
                    .debug_pause(task.into(), self.sequence)
                    .map_err(rejected)?;
                self.debug_advancing = lease.core_pause_generation.is_none();
                json!({"lease":DebugLease::from(lease),"pause_requested":true,"author_history_changed":false})
            }
            DebugIntent::Frames {
                lease,
                frames,
                values,
                bytes,
            } => {
                let lease: cell_runtime::DebugTaskLease = lease.into();
                if lease.core_pause_generation.is_some() {
                    debug_output::frames(
                        live.run
                            .session()
                            .debug_frames(
                                &lease,
                                blueprint::DebugSnapshotLimits {
                                    frames,
                                    values,
                                    bytes,
                                },
                            )
                            .map_err(rejected)?,
                        lease,
                    )
                } else {
                    json!({"lease":DebugLease::from(lease),"snapshot":null,"waiting":true,"author_history_changed":false})
                }
            }
            DebugIntent::Variables {
                lease,
                offset,
                limit,
                bytes,
            } => debug_output::variables(
                live.run
                    .session()
                    .debug_variables(&lease.into(), offset, limit, bytes)
                    .map_err(rejected)?,
            ),
            DebugIntent::Breakpoints {
                instance,
                sources,
                stop_on_entry,
            } => {
                live.run
                    .session_mut()
                    .set_debug_policy(
                        instance.into(),
                        blueprint::DebugPolicy {
                            breakpoints: sources.into_iter().map(Into::into).collect(),
                            stop_on_entry,
                            ..Default::default()
                        },
                    )
                    .map_err(rejected)?;
                json!({"instance":instance,"policy_updated":true,"lease":live.run.session().debug_selection().map(DebugLease::from),"author_history_changed":false})
            }
            control @ (DebugIntent::Continue { .. }
            | DebugIntent::StepInto { .. }
            | DebugIntent::StepOver { .. }
            | DebugIntent::StepOut { .. }
            | DebugIntent::Cancel { .. }) => {
                if self.debug_install.is_some() {
                    return Err(BridgeError::new(
                        "busy",
                        "original debug installation pending",
                    ));
                }
                let (lease, command) = match control {
                    DebugIntent::Continue { lease } => (lease, blueprint::DebugCommand::Continue),
                    DebugIntent::StepInto { lease } => (lease, blueprint::DebugCommand::StepInto),
                    DebugIntent::StepOver { lease } => (lease, blueprint::DebugCommand::StepOver),
                    DebugIntent::StepOut { lease } => (lease, blueprint::DebugCommand::StepOut),
                    DebugIntent::Cancel { lease } => (lease, blueprint::DebugCommand::Cancel),
                    _ => unreachable!(),
                };
                let mut lease: cell_runtime::DebugTaskLease = lease.into();
                if lease.host_generation == 0 {
                    if live.run.session().debug_selection().as_ref() != Some(&lease) {
                        return Err(BridgeError::new("invalid_handle", "pause lease retired"));
                    }
                    lease = live
                        .run
                        .session_mut()
                        .debug_pause(lease.task, self.sequence)
                        .map_err(rejected)?;
                }
                if !matches!(
                    command,
                    blueprint::DebugCommand::Cancel | blueprint::DebugCommand::Continue
                ) {
                    let epoch = self.driver.work_epoch().ok_or_else(|| {
                        BridgeError::new("budget_exceeded", "runtime epoch exhausted")
                    })?;
                    live.host.begin_library_advance_for_epoch(epoch);
                }
                let report = live
                    .run
                    .session_mut()
                    .debug_control(&lease, command, &mut live.host)
                    .map_err(rejected)?;
                self.debug_advancing = report
                    .lease
                    .as_ref()
                    .is_some_and(|lease| lease.core_pause_generation.is_none())
                    && matches!(
                        report.state,
                        cell_runtime::DebugTargetState::Active
                            | cell_runtime::DebugTargetState::Queued
                            | cell_runtime::DebugTargetState::Yielded
                    );
                let lease = report.lease.map(DebugLease::from);
                self.debug_install = report.install;
                json!({"lease":lease,"control_accepted":true,"author_history_changed":false})
            }
            DebugIntent::Watch {
                lease,
                pin_source,
                limits,
            } => {
                let pin = live
                    .run
                    .session()
                    .debug_watch(&lease.clone().into(), &pin_source.into(), limits.into())
                    .map_err(rejected)?;
                json!({"lease":lease,"pin":debug_output::inspection::pin(pin),"author_history_changed":false})
            }
            DebugIntent::Trace {
                lease,
                limit,
                bytes,
            } => debug_output::inspection::trace(
                live.run
                    .session()
                    .debug_trace(&lease.into(), limit, bytes)
                    .map_err(rejected)?,
            ),
            DebugIntent::History { limit, .. } => {
                json!({"history":live.run.session().debug_history(limit).map_err(rejected)?.into_iter().map(debug_output::inspection::history).collect::<Vec<_>>(),"author_history_changed":false})
            }
            _ => {
                return Err(BridgeError::unsupported(
                    "this private debug projection is not installed in the windowless Host",
                ));
            }
        };
        crate::automation::protocol::encode_bounded(&result, 16 * 1024 * 1024)?;
        Ok(result)
    }
    pub(super) fn progress_debug(&mut self) -> Result<(), BridgeError> {
        let Some(live) = self.live.as_mut() else {
            return Ok(());
        };
        if let Some(permit) = self.debug_install.as_ref() {
            if !live
                .host
                .debug_install_ready(live.run.session(), permit.identity())
                .map_err(rejected)?
            {
                return Ok(());
            }
            let permit = self.debug_install.take().expect("original permit");
            let identity = permit.identity().clone();
            live.run
                .session_mut()
                .with_debug_install(permit, |session| {
                    live.host
                        .pump_debug_install(session, &identity)
                        .map_err(cell_runtime::RuntimeError::host_failure)
                })
                .map_err(rejected)?;
            self.debug_advancing = live
                .run
                .session()
                .debug_selection()
                .is_some_and(|lease| lease.core_pause_generation.is_none());
        }
        if self.debug_advancing {
            let lease = live
                .run
                .session()
                .debug_selection()
                .ok_or_else(|| BridgeError::new("invalid_handle", "debug selection retired"))?;
            let epoch = self
                .driver
                .work_epoch()
                .ok_or_else(|| BridgeError::new("budget_exceeded", "runtime epoch exhausted"))?;
            live.host.begin_library_advance_for_epoch(epoch);
            let report = live
                .run
                .session_mut()
                .debug_advance(&lease, &mut live.host)
                .map_err(rejected)?;
            self.debug_advancing = report
                .lease
                .as_ref()
                .is_some_and(|lease| lease.core_pause_generation.is_none())
                && matches!(
                    report.state,
                    cell_runtime::DebugTargetState::Active
                        | cell_runtime::DebugTargetState::Queued
                        | cell_runtime::DebugTargetState::Yielded
                );
            self.debug_install = report.install;
        }
        Ok(())
    }
}
