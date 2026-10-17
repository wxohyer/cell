//! External public Number candidates use the original opaque endpoint permit.
//! A setter's ACK comes only from its original Runtime target FIFO item.
use super::*;
use cell_blueprint_function::public_number_host::{self, READ_OP, WRITE_OP};
use cell_runtime::LibraryPublicNumberTaskPermit;
#[derive(Default)]
pub(super) struct NumberPending {
    permit: Option<LibraryPublicNumberTaskPermit>,
    request: Option<platform::NumberRequest>,
    queued: bool,
    acknowledged: bool,
    pub(super) failure: Option<LibraryCallError>,
}
fn status(error: &LibraryCallError) -> u32 {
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
    #[cfg(test)]
    pub(in crate::application_runtime_host) fn external_number_request_queued(&self) -> bool {
        self.pending.values().any(|p| {
            p.number
                .as_ref()
                .is_some_and(|n| n.queued && !n.acknowledged)
        })
    }
    fn fail_number(&mut self, ticket: HostTaskHandle, error: LibraryCallError) {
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
    pub(in crate::application_runtime_host) fn drain_external_number(
        &mut self,
        session: &mut RunSession,
    ) -> Result<(), String> {
        if session.observe().state != RunState::Running {
            return Ok(());
        }
        let tickets: Vec<_> = self
            .function_tasks
            .pending
            .iter()
            .filter_map(|(ticket, p)| {
                (p.number.is_some() && p.completed.is_none()).then_some(*ticket)
            })
            .collect();
        for ticket in tickets {
            let mut work = self
                .function_tasks
                .pending
                .get_mut(&ticket)
                .unwrap()
                .number
                .take()
                .unwrap();
            let result = (|| -> Result<(), LibraryCallError> {
                if work.failure.is_some() {
                    return Ok(());
                }
                if work.permit.is_none() {
                    work.permit = Some(session.prepare_library_public_number_task(ticket, self)?);
                }
                let permit = work.permit.as_mut().unwrap();
                if work.acknowledged {
                    session.revalidate_library_public_number_task(permit, self)?;
                    return Ok(());
                }
                if work.queued {
                    if let Some(ack) = session.take_library_public_number_write_ack(permit, self)? {
                        let request = work
                            .request
                            .take()
                            .expect("original one setter candidate retained until typed ack");
                        let code = ack.as_ref().err().map_or(0, status);
                        work.failure = ack.err();
                        self.function_tasks
                            .pending
                            .get_mut(&ticket)
                            .unwrap()
                            .task
                            .as_mut()
                            .unwrap()
                            .reply_number(request, code, 0.0)?;
                        work.acknowledged = true;
                    }
                    return Ok(());
                }
                session.revalidate_library_public_number_task(permit, self)?;
                let Some(request) = self
                    .function_tasks
                    .pending
                    .get_mut(&ticket)
                    .unwrap()
                    .task
                    .as_mut()
                    .unwrap()
                    .number_request()?
                else {
                    return Ok(());
                };
                let guest = request.guest()?;
                public_number_host::validate_request(
                    self.function_tasks
                        .pending
                        .get(&ticket)
                        .unwrap()
                        .binding
                        .spec(),
                    &guest,
                )
                .map_err(crate::builtin_function_libraries::sdk_error)?;
                let result = if guest.op == READ_OP {
                    session.read_library_public_number_task(permit, self)
                } else if guest.op == WRITE_OP {
                    match session.submit_library_public_number_write(permit, guest.value, self) {
                        Ok(()) => {
                            work.queued = true;
                            work.request = Some(request);
                            return Ok(());
                        }
                        Err(error) => Err(error),
                    }
                } else {
                    unreachable!("SDK exact spec/op validated")
                };
                let (code, value) = match result {
                    Ok(value) => (0, if value == 0.0 { 0.0 } else { value }),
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
                    .reply_number(request, code, value)?;
                work.acknowledged = true;
                Ok(())
            })();
            self.function_tasks.pending.get_mut(&ticket).unwrap().number = Some(work);
            if let Err(error) = result {
                self.function_tasks.fail_number(ticket, error)
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_failure_mapping_never_promotes_business_to_host_business() {
        for (kind, expected) in [
            (LibraryCallErrorKind::Permission, 1),
            (LibraryCallErrorKind::Budget, 2),
            (LibraryCallErrorKind::Cancelled, 3),
            (LibraryCallErrorKind::Unavailable, 4),
            (LibraryCallErrorKind::Input, 5),
            (LibraryCallErrorKind::Business, 6),
        ] {
            assert_eq!(
                status(&LibraryCallError::new(kind, "test.host", "parent failure")),
                expected
            );
        }
    }
}
