//! No borrowed Context crosses an await. Only Runtime's opaque identity permit
//! and the platform's one pending token-bound candidate are retained here.
use super::*;
use cell_blueprint_function::animator_host::{self, READ_OP, SEEK_OP};
use cell_runtime::{LibraryAnimatorTaskOperation, LibraryAnimatorTaskPermit};
#[derive(Default)]
pub(crate) struct AnimatorPending {
    permit: Option<LibraryAnimatorTaskPermit>,
    request: Option<platform::AnimatorRequest>,
    acknowledged: bool,
    pub(crate) failure: Option<LibraryCallError>,
}
pub fn status(error: &LibraryCallError) -> u32 {
    match error.kind {
        LibraryCallErrorKind::Permission => 1,
        LibraryCallErrorKind::Budget => 2,
        LibraryCallErrorKind::Cancelled => 3,
        LibraryCallErrorKind::Unavailable => 4,
        LibraryCallErrorKind::Input => 5,
        _ => 6,
    }
}
impl FunctionTaskHost {
    pub fn fail_animator(&mut self, ticket: HostTaskHandle, error: LibraryCallError) {
        if let Some(p) = self.pending.get_mut(&ticket) {
            if let Some(task) = &p.task {
                task.cancel()
            }
            if !matches!(p.completed, Some(Err(_))) {
                p.completed = Some(Err(error));
            }
            p.output = None;
        }
    }
}
impl crate::application_runtime_host::ApplicationRuntimeHost {
    #[cfg(any(test, feature = "test-support"))]
    pub fn hold_external_animator_seek_for_test(&mut self, hold: bool) {
        self.function_tasks.test_hold_animator_seek = hold;
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn external_animator_seek_staged_for_test(&self) -> bool {
        self.function_tasks.pending.values().any(|p| {
            p.animator
                .as_ref()
                .and_then(|w| w.request.as_ref())
                .is_some_and(|r| r.guest().is_ok_and(|r| r.op == SEEK_OP))
        })
    }

    pub fn drain_external_animator(&mut self, session: &mut RunSession) -> Result<(), String> {
        let state = session.observe().state;
        if state != RunState::Running {
            return Ok(());
        }
        // Resume must synchronize the real model gate before this Host safe point;
        // no animation clock is advanced by a child continuation notification.
        self.scene_host.synchronize_gate(state);
        let tickets: Vec<_> = self
            .function_tasks
            .pending
            .iter()
            .filter_map(|(t, p)| (p.animator.is_some() && p.completed.is_none()).then_some(*t))
            .collect();
        for ticket in tickets {
            let mut work = self
                .function_tasks
                .pending
                .get_mut(&ticket)
                .unwrap()
                .animator
                .take()
                .unwrap();
            let result = (|| -> Result<(), LibraryCallError> {
                if work.failure.is_some() {
                    return Ok(());
                }
                if work.permit.is_none() {
                    work.permit = Some(session.prepare_library_animator_task(ticket, self)?);
                }
                let permit = work.permit.as_ref().unwrap();
                session.revalidate_library_animator_task(permit, self)?;
                if work.acknowledged {
                    return Ok(());
                }
                if work.request.is_none() {
                    work.request = self
                        .function_tasks
                        .pending
                        .get_mut(&ticket)
                        .unwrap()
                        .task
                        .as_mut()
                        .unwrap()
                        .animator_request()?;
                }
                #[cfg(any(test, feature = "test-support"))]
                if self.function_tasks.test_hold_animator_seek
                    && work
                        .request
                        .as_ref()
                        .is_some_and(|request| request.guest().is_ok_and(|r| r.op == SEEK_OP))
                {
                    return Ok(());
                }
                if work.request.is_none() || !session.library_animator_task_ready(permit, self)? {
                    return Ok(());
                }
                let request = work.request.take().unwrap();
                let guest = request.guest()?;
                animator_host::validate_request(
                    self.function_tasks
                        .pending
                        .get(&ticket)
                        .unwrap()
                        .binding
                        .spec(),
                    &guest,
                )
                .map_err(crate::functions::builtin::sdk_error)?;
                let operation = match guest.op {
                    READ_OP => LibraryAnimatorTaskOperation::ReadSeconds,
                    SEEK_OP => LibraryAnimatorTaskOperation::SeekSeconds(guest.value),
                    _ => unreachable!("SDK op validated"),
                };
                // Runtime reconstructs a short proof, preflights epochs and calls our narrow
                // HostDispatcher synchronously. Neither callback borrows/reenters RunSession.
                let result = session.perform_library_animator_task(permit, operation, self);
                let (code, value) = match result {
                    Ok(value) => (0, value),
                    Err(error) => {
                        let code = status(&error);
                        work.failure = Some(error);
                        (code, 0.0)
                    }
                };
                self.function_tasks
                    .pending
                    .get_mut(&ticket)
                    .unwrap()
                    .task
                    .as_mut()
                    .unwrap()
                    .reply_animator(request, code, value)?;
                work.acknowledged = true;
                Ok(())
            })();
            self.function_tasks
                .pending
                .get_mut(&ticket)
                .unwrap()
                .animator = Some(work);
            if let Err(error) = result {
                self.function_tasks.fail_animator(ticket, error)
            }
        }
        Ok(())
    }
}
