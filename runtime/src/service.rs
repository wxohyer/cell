//! Accepted application service lifetime is independent from its initiating VM receipt.
//! Continuations still use the existing HostTask FIFO; there is no service scheduler.
use crate::*;
use blueprint::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostTaskLifetime {
    Invocation,
    Application(OwnerHandle),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CancelDisposition {
    CancelWork,
    DetachReceipt,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceCompletion {
    /// The result entered the initiating caller's existing FIFO.
    Delivered,
    /// The accepted result is retained while paused or queue capacity is unavailable.
    Pending,
    /// The initiating invocation retired; work completed without reviving that receipt.
    Detached,
}
#[derive(Clone, Debug)]
pub struct ServiceWaitObservation {
    pub ticket: HostTaskHandle,
    pub origin: InvocationScope,
    pub application: OwnerHandle,
    pub call: EffectCallId,
    pub receipt_attached: bool,
    pub reply_pending: bool,
}
pub(crate) struct ServiceRecord {
    origin: InvocationScope,
    application: OwnerHandle,
    call: EffectCallId,
    order: u64,
    attached: bool,
    cancelling: bool,
    reply: Option<Result<HostValues, String>>,
}
#[derive(Default)]
pub(crate) struct Services {
    records: BTreeMap<HostTaskHandle, ServiceRecord>,
}
const FAILURE_RESERVE: usize = 256;
fn payload_bytes(reply: &Result<HostValues, String>) -> usize {
    match reply {
        Ok(values) => values
            .iter()
            .map(|(key, value)| {
                key.len()
                    .saturating_add(crate::events::value_bytes(value).unwrap_or(usize::MAX))
            })
            .fold(0usize, usize::saturating_add),
        Err(message) => message.len(),
    }
}
impl RunSession {
    pub(crate) fn inflight_bytes(&self, scope: &InvocationScope) -> usize {
        if self.scheduler.tasks.contains_key(&scope.task) {
            return 0;
        }
        self.inflight_allocation
            .filter(|(current, _)| current == scope)
            .map_or(0, |(_, bytes)| bytes)
    }
    pub(crate) fn total_task_count(&self) -> usize {
        self.scheduler
            .tasks
            .len()
            .saturating_add(self.numeric_batches.jobs.len())
            .saturating_add(self.service_count())
            .saturating_add(
                self.public
                    .requests
                    .values()
                    .filter(|request| !matches!(request.work, crate::public::PublicWork::Vm))
                    .count(),
            )
    }
    pub(crate) fn service_count(&self) -> usize {
        self.services.records.len()
    }
    pub(crate) fn service_bytes(&self) -> usize {
        self.services
            .records
            .values()
            .map(|record| {
                std::mem::size_of::<ServiceRecord>()
                    .saturating_add(record.call.node.len())
                    .saturating_add(FAILURE_RESERVE)
                    .saturating_add(record.reply.as_ref().map_or(0, |reply| {
                        payload_bytes(reply).saturating_sub(FAILURE_RESERVE)
                    }))
            })
            .fold(0usize, usize::saturating_add)
    }
    pub(crate) fn preflight_service(
        &self,
        scope: &InvocationScope,
        call: &EffectCallId,
        application: OwnerHandle,
    ) -> RuntimeResult<()> {
        self.ensure_open()?;
        scope
            .validate()
            .map_err(|message| RuntimeError::new(RuntimeErrorKind::Protocol, message))?;
        self.instance(scope.instance)?;
        let owner = self.owners.get(self.run, application)?;
        if owner.kind != OwnerKind::Application
            || owner.state != OwnerState::Ready
            || call.invocation != scope.invocation
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "service needs a ready Application owner and exact invocation",
            ));
        }
        let mut ancestor = Some(scope.owner);
        let mut found = false;
        while let Some(handle) = ancestor {
            let record = self.owners.get(self.run, handle)?;
            if handle == application {
                found = true;
                break;
            }
            ancestor = record.parent;
        }
        if !found {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "service Application is outside initiating owner ancestry",
            ));
        }
        let missing = usize::from(!self.scheduler.tasks.contains_key(&scope.task));
        let bytes = std::mem::size_of::<ServiceRecord>()
            .saturating_add(call.node.len())
            .saturating_add(FAILURE_RESERVE);
        if self.total_task_count().saturating_add(missing + 1) > self.limits.tasks
            || self
                .live_bytes()
                .saturating_add(self.inflight_bytes(scope))
                .saturating_add(bytes)
                > self.limits.live_bytes
            || self.scheduler.order == u64::MAX
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "accepted service reservation exceeds task/allocation budget",
            ));
        }
        Ok(())
    }
    pub(crate) fn accept_service(
        &mut self,
        scope: InvocationScope,
        call: EffectCallId,
        application: OwnerHandle,
        ticket: HostTaskHandle,
    ) -> RuntimeResult<()> {
        if ticket.instance != scope.instance
            || self.services.records.contains_key(&ticket)
            || self.scheduler.host_tickets.contains_key(&ticket)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "service returned a foreign or reused receipt ticket",
            ));
        }
        let order = self.scheduler.next_order()?;
        self.services.records.insert(
            ticket,
            ServiceRecord {
                origin: scope,
                application,
                call,
                order,
                attached: true,
                cancelling: false,
                reply: None,
            },
        );
        Ok(())
    }
    pub fn service_wait(&self, ticket: HostTaskHandle) -> RuntimeResult<ServiceWaitObservation> {
        let record = self
            .services
            .records
            .get(&ticket)
            .filter(|record| !record.cancelling)
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::InvalidHandle,
                    "unknown, consumed or retired service receipt",
                )
            })?;
        self.owners.get(self.run, record.application)?;
        Ok(ServiceWaitObservation {
            ticket,
            origin: record.origin,
            application: record.application,
            call: record.call.clone(),
            receipt_attached: record.attached,
            reply_pending: record.reply.is_some(),
        })
    }
    pub fn complete_service_task(
        &mut self,
        ticket: HostTaskHandle,
        mut result: Result<HostValues, String>,
    ) -> RuntimeResult<ServiceCompletion> {
        self.ensure_open()?;
        let observation = self.service_wait(ticket)?;
        if observation.reply_pending {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "service result is already accepted",
            ));
        }
        if !observation.receipt_attached {
            self.services.records.remove(&ticket);
            return Ok(ServiceCompletion::Detached);
        }
        result = match result {
            Ok(values) => Ok(self.admit_host_values(observation.origin.instance, values)?),
            Err(error) => Err(error),
        };
        let bytes = payload_bytes(&result);
        if bytes > self.limits.event_bytes
            || self
                .live_bytes()
                .saturating_add(bytes.saturating_sub(FAILURE_RESERVE))
                > self.limits.live_bytes
        {
            result = Err("service completion exceeds allocation budget".into());
        }
        if let Err(message) = &mut result {
            let mut end = message
                .len()
                .min(FAILURE_RESERVE.min(self.limits.event_bytes));
            while !message.is_char_boundary(end) {
                end -= 1;
            }
            message.truncate(end);
        }
        self.services.records.get_mut(&ticket).unwrap().reply = Some(result);
        if self.state == RunState::Paused {
            return Ok(ServiceCompletion::Pending);
        }
        self.flush_one_service_reply(ticket)
    }
    fn flush_one_service_reply(
        &mut self,
        ticket: HostTaskHandle,
    ) -> RuntimeResult<ServiceCompletion> {
        let mut record = self.services.records.remove(&ticket).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::InvalidHandle, "service receipt retired")
        })?;
        if !record.attached
            || self.scheduler.host_tickets.get(&ticket) != Some(&record.origin.task)
            || self
                .scheduler
                .tasks
                .get(&record.origin.task)
                .is_none_or(|task| task.scope != record.origin)
        {
            return Ok(ServiceCompletion::Detached);
        }
        let mut result = record.reply.take().expect("flush only accepted replies");
        if let Ok(values) = &result
            && values.values().any(|value| {
                self.validate_value_for_instance(record.origin.instance, value)
                    .is_err()
            })
        {
            result = Err("service result contains a retired or unfrozen reference".into());
        }
        match self.complete_host_task(ticket, result.clone()) {
            Ok(()) => Ok(ServiceCompletion::Delivered),
            Err(error) if error.kind == RuntimeErrorKind::Budget => {
                record.reply = Some(result);
                self.services.records.insert(ticket, record);
                Ok(ServiceCompletion::Pending)
            }
            Err(error) => Err(error),
        }
    }
    /// StopWorld may deliver only the selected VM's already accepted reply, without running queues.
    pub(crate) fn flush_debug_service_reply(
        &mut self,
        scope: InvocationScope,
        ticket: HostTaskHandle,
    ) -> RuntimeResult<()> {
        if self
            .services
            .records
            .get(&ticket)
            .is_some_and(|record| record.origin == scope && record.reply.is_some())
        {
            self.flush_one_service_reply(ticket)?;
        }
        Ok(())
    }
    pub(crate) fn flush_service_replies(&mut self) {
        let mut replies = self
            .services
            .records
            .iter()
            .filter(|(_, record)| record.reply.is_some() && !record.cancelling)
            .map(|(ticket, record)| (record.order, *ticket))
            .collect::<Vec<_>>();
        replies.sort_by_key(|(order, _)| *order);
        for (_, ticket) in replies {
            match self.flush_one_service_reply(ticket) {
                Ok(ServiceCompletion::Pending) => break,
                Ok(_) => {}
                Err(error) => self.diagnose(error),
            }
        }
    }
    pub(crate) fn detach_service_receipt(
        &mut self,
        scope: &InvocationScope,
        ticket: HostTaskHandle,
        host: &mut dyn HostDispatcher,
    ) -> bool {
        let Some(record) = self
            .services
            .records
            .get_mut(&ticket)
            .filter(|record| record.origin == *scope)
        else {
            return false;
        };
        let completed = record.reply.is_some();
        if record.attached && !record.cancelling {
            record.attached = false;
            record.reply = None;
            host.cancel_task_with_disposition(scope, ticket, CancelDisposition::DetachReceipt);
        }
        if completed && !record.cancelling {
            self.services.records.remove(&ticket);
        }
        true
    }
    pub(crate) fn retire_services(
        &mut self,
        owners: &BTreeSet<OwnerId>,
        host: &mut dyn HostDispatcher,
    ) {
        let mut tickets = self
            .services
            .records
            .iter()
            .map(|(ticket, record)| (record.order, *ticket))
            .collect::<Vec<_>>();
        tickets.sort_by_key(|(order, _)| *order);
        for (_, ticket) in tickets {
            let record = self.services.records.get_mut(&ticket).unwrap();
            if owners.contains(&record.application.owner) {
                record.cancelling = true;
                record.reply = None;
                host.cancel_task_with_disposition(
                    &record.origin,
                    ticket,
                    CancelDisposition::CancelWork,
                );
            } else if owners.contains(&record.origin.owner.owner) && record.attached {
                // Preserve a consumed-receipt tombstone through this cancellation sweep,
                // so VM.cancel does not reinterpret DetachReceipt as CancelWork.
                if record.reply.is_some() {
                    record.cancelling = true;
                }
                record.attached = false;
                record.reply = None;
                host.cancel_task_with_disposition(
                    &record.origin,
                    ticket,
                    CancelDisposition::DetachReceipt,
                );
            }
        }
    }
    pub(crate) fn finish_retiring_services(&mut self) {
        self.services.records.retain(|_, record| !record.cancelling);
    }
}
