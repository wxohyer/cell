//! Parent-event-loop arbitration for one pending external progress exchange.
//! A guest never obtains the opaque Runtime observation permit or Run grants.
use super::*;
use cell_blueprint_function::host_task::{GuestRequest, MAX_HOST_BYTES, MAX_HOST_REQUESTS};
use cell_runtime::{LibraryObservation, LibraryObservationKind, LibraryObservationPermit};
#[derive(Default)]
pub(crate) struct ProgressPending {
    permit: Option<Arc<LibraryObservationPermit>>,
    last: Option<GuestRequest>,
    bytes: usize,
}
impl ProgressPending {
    pub fn charge(&mut self, request: GuestRequest) -> Result<(), LibraryCallError> {
        GuestRequest::decode(&request.encode()).map_err(crate::functions::builtin::sdk_error)?;
        let next = self.last.map_or(1, |r| r.seq.saturating_add(1));
        if request.seq != next
            || request.seq > MAX_HOST_REQUESTS
            || self
                .last
                .is_some_and(|r| r.total != request.total || request.completed < r.completed)
        {
            return Err(failure(
                LibraryCallErrorKind::Protocol,
                "host_progress",
                "Host request differs from original sequence",
            ));
        }
        self.bytes = self
            .bytes
            .checked_add(104)
            .filter(|b| *b <= MAX_HOST_BYTES)
            .ok_or_else(|| {
                failure(
                    LibraryCallErrorKind::Budget,
                    "host_progress",
                    "Host wire cumulative budget exceeded",
                )
            })?;
        self.last = Some(request);
        Ok(())
    }
}
impl FunctionTaskHost {
    pub fn take_progress_finished(
        &mut self,
    ) -> Vec<(InvocationScope, EffectCallId, Option<LibraryCallErrorKind>)> {
        std::mem::take(&mut self.progress_finished)
    }
    pub fn revoke_external_progress(&mut self) {
        let tickets: Vec<_> = self
            .pending
            .iter()
            .filter_map(|(t, p)| p.progress.is_some().then_some(*t))
            .collect();
        for ticket in tickets {
            self.fail_progress(
                ticket,
                failure(
                    LibraryCallErrorKind::Permission,
                    "host_progress_revoked",
                    "external progress was revoked for this Run",
                ),
            );
        }
    }
    pub fn fail_progress(&mut self, ticket: HostTaskHandle, error: LibraryCallError) {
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
    pub fn drain_external_progress(&mut self, session: &mut RunSession) -> Result<(), String> {
        // Paused retains one bounded exchange without letting the guest resume work.
        // Revocation cancels the process/Worker separately and never sends an ACK.
        if session.observe().state != RunState::Running {
            return Ok(());
        }
        let tickets: Vec<_> = self
            .function_tasks
            .pending
            .iter()
            .filter_map(|(t, p)| (p.progress.is_some() && p.completed.is_none()).then_some(*t))
            .collect();
        for ticket in tickets {
            let existing = self
                .function_tasks
                .pending
                .get(&ticket)
                .and_then(|p| p.progress.as_ref())
                .and_then(|p| p.permit.clone());
            let permit = match existing {
                Some(p) => {
                    if let Err(e) = session.revalidate_library_observation_permit(&p, self) {
                        self.function_tasks.fail_progress(ticket, e);
                        continue;
                    }
                    p
                }
                None => match session.prepare_library_observation_permit(ticket, self) {
                    Ok(p) => {
                        let p = Arc::new(p);
                        let Some(progress) = self
                            .function_tasks
                            .pending
                            .get_mut(&ticket)
                            .and_then(|pending| pending.progress.as_mut())
                        else {
                            continue;
                        };
                        progress.permit = Some(p.clone());
                        p
                    }
                    Err(e) => {
                        self.function_tasks.fail_progress(ticket, e);
                        continue;
                    }
                },
            };
            let Some(task) = self
                .function_tasks
                .pending
                .get_mut(&ticket)
                .and_then(|pending| pending.task.as_mut())
            else {
                continue;
            };
            let request = match task.host_request() {
                Ok(Some(r)) => r,
                Ok(None) => continue,
                Err(e) => {
                    self.function_tasks.fail_progress(ticket, e);
                    continue;
                }
            };
            let guest = match request.guest().and_then(|g| {
                let progress = self
                    .function_tasks
                    .pending
                    .get_mut(&ticket)
                    .and_then(|pending| pending.progress.as_mut())
                    .ok_or_else(|| {
                        failure(
                            LibraryCallErrorKind::Protocol,
                            "host_progress",
                            "Host progress state retired",
                        )
                    })?;
                progress.charge(g)?;
                Ok(g)
            }) {
                Ok(g) => g,
                Err(e) => {
                    self.function_tasks.fail_progress(ticket, e);
                    continue;
                }
            };
            let observation = LibraryObservation {
                sequence: guest.seq as u64,
                kind: LibraryObservationKind::Progress {
                    completed: guest.completed,
                    total: guest.total,
                    label: "外部任务".into(),
                },
            };
            // Runtime validates the original suspension, frozen binding, source, current
            // authorization and cumulative ledgers before the disposable UI projection.
            let accepted = session.accept_library_observation(&permit, observation, self);
            if let Err(error) = accepted {
                self.function_tasks.fail_progress(ticket, error);
                continue;
            }
            let Some(task) = self
                .function_tasks
                .pending
                .get_mut(&ticket)
                .and_then(|pending| pending.task.as_mut())
            else {
                continue;
            };
            let reply = task.reply_host(request, true);
            if let Err(error) = reply {
                self.function_tasks.fail_progress(ticket, error)
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_counters_and_wire_budget_cannot_be_reset() {
        let mut p = ProgressPending::default();
        for seq in 1..=32 {
            p.charge(GuestRequest {
                seq,
                op: 1,
                completed: seq as u64,
                total: 32,
            })
            .unwrap();
        }
        assert_eq!(p.bytes, 3328);
        assert!(
            p.charge(GuestRequest {
                seq: 33,
                op: 1,
                completed: 32,
                total: 32
            })
            .is_err()
        );
        assert!(
            p.charge(GuestRequest {
                seq: 1,
                op: 1,
                completed: 0,
                total: 32
            })
            .is_err()
        );
    }
    #[test]
    fn fixed_total_and_monotonic_progress_are_required() {
        let mut p = ProgressPending::default();
        p.charge(GuestRequest {
            seq: 1,
            op: 1,
            completed: 2,
            total: 10,
        })
        .unwrap();
        for (completed, total) in [(1, 10), (3, 11)] {
            assert!(
                p.charge(GuestRequest {
                    seq: 2,
                    op: 1,
                    completed,
                    total
                })
                .is_err()
            );
        }
        assert_eq!(p.bytes, 104);
    }
}
