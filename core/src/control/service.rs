use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};

use super::policy::{ControlAuthorizer, ControlPolicy};
use super::{
    ArgumentSpec, BuildMode, CommandSpec, CommandState, ControlError, ControlEvent,
    ControlEventKind, ControlOperation, ControlPayload, ControlRegistry, ControlRequest,
    ControlResponse, ControlValue, EntryFlags, EntryKind, EntrySnapshot, HistoryEntry, ParsedLine,
    Permission, Persistence, Principal, PrincipalOrigin, RequestId, SettingsImportReport,
    SettingsSnapshot, ValueKind, ValueSource, VariableSnapshot, parse_line, split_args,
};

#[derive(Clone, Debug)]
pub struct ControlConfig {
    pub build_mode: BuildMode,
    pub remote_enabled: bool,
    pub max_history_entries: usize,
    pub max_events: usize,
    pub max_queued_requests: usize,
    pub max_queued_bytes: usize,
    pub max_request_bytes: usize,
    pub max_requests_per_tick: usize,
    pub max_tick_duration: std::time::Duration,
}

impl Default for ControlConfig {
    fn default() -> Self {
        Self {
            build_mode: BuildMode::Development,
            remote_enabled: false,
            max_history_entries: 256,
            max_events: 2_048,
            max_queued_requests: 256,
            max_queued_bytes: 1024 * 1024,
            max_request_bytes: 16 * 1024,
            max_requests_per_tick: 64,
            max_tick_duration: std::time::Duration::from_millis(2),
        }
    }
}

#[derive(Clone, Debug)]
pub struct SubmittedRequest {
    pub id: RequestId,
    cancelled: Arc<AtomicBool>,
}
impl SubmittedRequest {
    /// Cancels queued work. A synchronous handler that has started is not preempted.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}
struct QueueReservation {
    bytes: Arc<AtomicUsize>,
    size: usize,
}
impl Drop for QueueReservation {
    fn drop(&mut self) {
        self.bytes.fetch_sub(self.size, Ordering::Relaxed);
    }
}
struct QueuedRequest {
    request: ControlRequest,
    cancelled: Arc<AtomicBool>,
    reservation: QueueReservation,
}
fn request_bytes(request: &ControlRequest) -> usize {
    let base = std::mem::size_of::<ControlRequest>()
        .saturating_add(request.target.len())
        .saturating_add(request.principal.name.len());
    let payload = match &request.operation {
        ControlOperation::ExecuteLine(line) => line.len(),
        ControlOperation::Get { name }
        | ControlOperation::Reset { name, .. }
        | ControlOperation::Save { name }
        | ControlOperation::Describe { name } => name.len(),
        ControlOperation::Set { name, value, .. } => name.len().saturating_add(value.len()),
        ControlOperation::List { prefix } => prefix.len(),
        ControlOperation::Invoke { name, arguments } => {
            arguments.iter().fold(name.len(), |n, a| {
                n.saturating_add(std::mem::size_of::<String>())
                    .saturating_add(a.len())
            })
        }
    };
    base.saturating_add(payload)
}
#[derive(Clone)]
pub struct ControlHandle {
    sender: mpsc::SyncSender<QueuedRequest>,
    next_request_id: Arc<AtomicU64>,
    queued_bytes: Arc<AtomicUsize>,
    max_queued_bytes: usize,
    max_request_bytes: usize,
}
impl ControlHandle {
    pub fn submit(
        &self,
        principal: Principal,
        target: impl Into<String>,
        operation: ControlOperation,
    ) -> Result<RequestId, ControlError> {
        self.submit_cancellable(principal, target, operation)
            .map(|submitted| submitted.id)
    }
    pub fn submit_cancellable(
        &self,
        principal: Principal,
        target: impl Into<String>,
        operation: ControlOperation,
    ) -> Result<SubmittedRequest, ControlError> {
        let id = RequestId(self.next_request_id.fetch_add(1, Ordering::Relaxed));
        let request = ControlRequest {
            id,
            principal,
            target: target.into(),
            operation,
        };
        let size = request_bytes(&request);
        if size > self.max_request_bytes {
            return Err(ControlError::RequestTooLarge);
        }
        self.queued_bytes
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                n.checked_add(size)
                    .filter(|total| *total <= self.max_queued_bytes)
            })
            .map_err(|_| ControlError::QueueFull)?;
        let reservation = QueueReservation {
            bytes: self.queued_bytes.clone(),
            size,
        };
        let cancelled = Arc::new(AtomicBool::new(false));
        let queued = QueuedRequest {
            request,
            cancelled: cancelled.clone(),
            reservation,
        };
        self.sender.try_send(queued).map_err(|error| match error {
            mpsc::TrySendError::Full(_) => ControlError::QueueFull,
            mpsc::TrySendError::Disconnected(_) => ControlError::Disconnected,
        })?;
        Ok(SubmittedRequest { id, cancelled })
    }
}

pub struct ControlService {
    registry: ControlRegistry,
    authorizer: ControlAuthorizer,
    config: ControlConfig,
    receiver: mpsc::Receiver<QueuedRequest>,
    handle: ControlHandle,
    next_sequence: u64,
    events: VecDeque<ControlEvent>,
    history: VecDeque<HistoryEntry>,
}

impl Default for ControlService {
    fn default() -> Self {
        Self::new(ControlConfig::default())
    }
}

impl ControlService {
    pub fn new(config: ControlConfig) -> Self {
        let (sender, receiver) = mpsc::sync_channel(config.max_queued_requests);
        let next_request_id = Arc::new(AtomicU64::new(1));
        Self {
            registry: ControlRegistry::new(),
            authorizer: ControlAuthorizer::new(),
            config: config.clone(),
            receiver,
            handle: ControlHandle {
                sender,
                next_request_id,
                queued_bytes: Arc::new(AtomicUsize::new(0)),
                max_queued_bytes: config.max_queued_bytes,
                max_request_bytes: config.max_request_bytes,
            },
            next_sequence: 1,
            events: VecDeque::new(),
            history: VecDeque::new(),
        }
    }

    pub fn registry(&self) -> &ControlRegistry {
        &self.registry
    }

    pub fn registry_mut(&mut self) -> &mut ControlRegistry {
        &mut self.registry
    }

    pub fn handle(&self) -> ControlHandle {
        self.handle.clone()
    }

    pub fn execute_line(
        &mut self,
        principal: Principal,
        target: impl Into<String>,
        line: impl Into<String>,
    ) -> ControlResponse {
        self.request(
            principal,
            target,
            ControlOperation::ExecuteLine(line.into()),
        )
    }

    pub fn request(
        &mut self,
        principal: Principal,
        target: impl Into<String>,
        operation: ControlOperation,
    ) -> ControlResponse {
        let id = RequestId(self.handle.next_request_id.fetch_add(1, Ordering::Relaxed));
        self.process_request(ControlRequest {
            id,
            principal,
            target: target.into(),
            operation,
        })
    }

    pub fn process_pending(&mut self) -> Vec<ControlResponse> {
        self.process_pending_with_budget(
            self.config.max_requests_per_tick,
            self.config.max_tick_duration,
        )
    }

    /// Budgets apply between handlers; handlers themselves must return promptly.
    pub fn process_pending_with_budget(
        &mut self,
        max_requests: usize,
        max_duration: std::time::Duration,
    ) -> Vec<ControlResponse> {
        let start = web_time::Instant::now();
        let mut responses = Vec::new();
        while responses.len() < max_requests && start.elapsed() < max_duration {
            let Ok(QueuedRequest {
                request,
                cancelled,
                reservation,
            }) = self.receiver.try_recv()
            else {
                break;
            };
            drop(reservation);
            let response = if cancelled.load(Ordering::Relaxed) {
                let response = ControlResponse::failure(request.id, ControlError::Cancelled);
                self.push_event(ControlEventKind::Response(Box::new(response.clone())));
                response
            } else {
                self.process_request(request)
            };
            responses.push(response);
        }
        responses
    }

    pub fn publish_observed(
        &mut self,
        name: &str,
        value: impl Into<ControlValue>,
    ) -> Result<VariableSnapshot, ControlError> {
        let (change, snapshot) = self.registry.publish_variable(name, value.into())?;
        if !snapshot.spec.flags.sensitive {
            self.push_event(ControlEventKind::VariableChanged(change));
        }
        Ok(snapshot)
    }

    /// Applies a trusted host-provided value layer without going through a user request.
    pub fn set_layer(
        &mut self,
        name: &str,
        value: &str,
        source: ValueSource,
    ) -> Result<VariableSnapshot, ControlError> {
        validate_host_source(source)?;
        let (change, snapshot) = self.registry.set_variable(name, value, source)?;
        if !snapshot.spec.flags.sensitive {
            self.push_event(ControlEventKind::VariableChanged(change));
        }
        Ok(snapshot)
    }

    /// Removes a trusted host-provided value layer.
    pub fn reset_layer(
        &mut self,
        name: &str,
        source: ValueSource,
    ) -> Result<VariableSnapshot, ControlError> {
        validate_host_source(source)?;
        let (change, snapshot) = self.registry.reset_variable(name, source)?;
        if !snapshot.spec.flags.sensitive {
            self.push_event(ControlEventKind::VariableChanged(change));
        }
        Ok(snapshot)
    }

    /// Exports a storage-neutral User or Project settings document.
    pub fn export_settings(&self, scope: Persistence) -> Result<SettingsSnapshot, ControlError> {
        self.registry.export_settings(scope)
    }

    /// Atomically validates and imports a storage-neutral settings document.
    pub fn import_settings(
        &mut self,
        snapshot: &SettingsSnapshot,
    ) -> Result<SettingsImportReport, ControlError> {
        let report = self.registry.import_settings(snapshot)?;
        for change in &report.changes {
            if !self.registry.is_sensitive(&change.name) {
                self.push_event(ControlEventKind::VariableChanged(change.clone()));
            }
        }
        Ok(report)
    }

    pub fn report_task_progress(
        &mut self,
        task_id: u64,
        progress: f32,
        message: impl Into<String>,
    ) {
        self.push_event(ControlEventKind::TaskProgress {
            task_id,
            progress: progress.clamp(0.0, 1.0),
            message: message.into(),
        });
    }

    pub fn complete_task(&mut self, task_id: u64, result: Result<String, ControlError>) {
        self.push_event(ControlEventKind::TaskCompleted { task_id, result });
    }

    pub fn drain_events(&mut self) -> impl Iterator<Item = ControlEvent> + '_ {
        self.events.drain(..)
    }

    pub fn history(&self) -> impl Iterator<Item = &HistoryEntry> {
        self.history.iter()
    }

    fn process_request(&mut self, request: ControlRequest) -> ControlResponse {
        if request_bytes(&request) > self.config.max_request_bytes {
            let response = ControlResponse::failure(request.id, ControlError::RequestTooLarge);
            self.push_event(ControlEventKind::Response(Box::new(response.clone())));
            return response;
        }

        let history_line = match &request.operation {
            ControlOperation::ExecuteLine(line) => Some(self.sanitize_history(line)),
            _ => None,
        };

        let result = self.dispatch(&request);
        let response = match result {
            Ok((payload, message, accepted)) => {
                if accepted {
                    ControlResponse::accepted(request.id, message, payload)
                } else {
                    ControlResponse::success(request.id, message, payload)
                }
            }
            Err(error) => ControlResponse::failure(
                request.id,
                if self.sensitive_operation(&request.operation) {
                    ControlError::Redacted
                } else {
                    error
                },
            ),
        };

        if let Some(line) = history_line {
            let sequence = self.next_sequence();
            self.push_history(HistoryEntry {
                sequence,
                request_id: request.id,
                principal_id: request.principal.id,
                principal: request.principal.name.clone(),
                target: request.target.clone(),
                line,
            });
        }
        self.push_event(ControlEventKind::Response(Box::new(response.clone())));
        response
    }

    fn dispatch(
        &mut self,
        request: &ControlRequest,
    ) -> Result<(ControlPayload, String, bool), ControlError> {
        let operation = match &request.operation {
            ControlOperation::ExecuteLine(line) => self.operation_from_line(parse_line(line)?)?,
            operation => operation.clone(),
        };
        let policy = self.policy();

        match operation {
            ControlOperation::ExecuteLine(_) => unreachable!("lines are parsed before dispatch"),
            ControlOperation::Get { name } => {
                let snapshot = self.registry.variable(&name)?;
                policy.check(
                    &request.principal,
                    snapshot.spec.read_permission,
                    snapshot.spec.flags,
                )?;
                Ok(variable_response(name, snapshot))
            }
            ControlOperation::Set {
                name,
                value,
                source,
            } => {
                validate_request_source(&request.principal, source)?;
                let snapshot = self.registry.variable(&name)?;
                policy.check(
                    &request.principal,
                    snapshot.spec.write_permission,
                    snapshot.spec.flags,
                )?;
                let (change, snapshot) = self.registry.set_variable(&name, &value, source)?;
                if !snapshot.spec.flags.sensitive {
                    self.push_event(ControlEventKind::VariableChanged(change));
                }
                Ok(variable_response(name, snapshot))
            }
            ControlOperation::Reset { name, source } => {
                validate_request_source(&request.principal, source)?;
                let snapshot = self.registry.variable(&name)?;
                policy.check(
                    &request.principal,
                    snapshot.spec.write_permission,
                    snapshot.spec.flags,
                )?;
                let (change, snapshot) = self.registry.reset_variable(&name, source)?;
                if !snapshot.spec.flags.sensitive {
                    self.push_event(ControlEventKind::VariableChanged(change));
                }
                Ok(variable_response(name, snapshot))
            }
            ControlOperation::Save { name } => {
                let snapshot = self.registry.variable(&name)?;
                policy.check(
                    &request.principal,
                    snapshot.spec.write_permission,
                    snapshot.spec.flags,
                )?;
                let (change, snapshot) = self.registry.save_variable(&name)?;
                if !snapshot.spec.flags.sensitive {
                    self.push_event(ControlEventKind::VariableChanged(change));
                }
                let message = format!(
                    "{} committed to {:?} layer",
                    name, snapshot.spec.persistence
                );
                Ok((ControlPayload::Variable(snapshot.into()), message, false))
            }
            ControlOperation::Describe { name } => {
                let entry = self
                    .registry
                    .entry(&name)
                    .or_else(|| builtin_entry(&name))
                    .ok_or_else(|| ControlError::NotFound(name.clone()))?;
                self.check_entry(&request.principal, &entry, policy)?;
                let message = describe_entry(&entry);
                Ok((ControlPayload::Entry(entry.into()), message, false))
            }
            ControlOperation::List { prefix } => {
                let mut entries =
                    self.registry
                        .visible_entries(&prefix, &request.principal, policy);
                entries.extend(
                    builtin_entries(&prefix).into_iter().filter(|entry| {
                        self.check_entry(&request.principal, entry, policy).is_ok()
                    }),
                );
                entries.sort_by(|left, right| left.name().cmp(right.name()));
                let variable_count = entries
                    .iter()
                    .filter(|entry| entry.kind() == EntryKind::Variable)
                    .count();
                let command_count = entries.len() - variable_count;
                let catalog = entries
                    .iter()
                    .map(|entry| format!("{}\t{}", entry.name(), entry.kind()))
                    .collect::<Vec<_>>()
                    .join("\n");
                let message = if catalog.is_empty() {
                    "0 variables, 0 commands".to_owned()
                } else {
                    format!("{variable_count} variables, {command_count} commands\n{catalog}")
                };
                Ok((
                    ControlPayload::Entries(entries.into_iter().map(Into::into).collect()),
                    message,
                    false,
                ))
            }
            ControlOperation::Invoke { name, arguments } => {
                let entry = self
                    .registry
                    .entry(&name)
                    .ok_or_else(|| ControlError::NotFound(name.clone()))?;
                self.check_entry(&request.principal, &entry, policy)?;
                if entry.kind() != EntryKind::Command {
                    return Err(ControlError::WrongEntryKind {
                        name,
                        expected: EntryKind::Command,
                    });
                }
                let output = self.registry.invoke_command(
                    entry.name(),
                    request.id,
                    request.principal.id,
                    request.principal.name.clone(),
                    request.target.clone(),
                    &arguments,
                )?;
                let accepted = matches!(output.state, CommandState::Accepted { .. });
                if let EntrySnapshot::Command(command) = &entry
                    && command.flags.sensitive
                {
                    Ok((ControlPayload::None, "<redacted>".to_owned(), accepted))
                } else {
                    let message = output.message.clone();
                    Ok((ControlPayload::Command(output), message, accepted))
                }
            }
        }
    }

    fn operation_from_line(&self, parsed: ParsedLine) -> Result<ControlOperation, ControlError> {
        Ok(match parsed {
            ParsedLine::Get { name } => ControlOperation::Get { name },
            ParsedLine::Set { name, value } => ControlOperation::Set {
                name,
                value,
                source: ValueSource::Session,
            },
            ParsedLine::Reset { name } => ControlOperation::Reset {
                name,
                source: ValueSource::Session,
            },
            ParsedLine::Save { name } => ControlOperation::Save { name },
            ParsedLine::Describe { name } => ControlOperation::Describe { name },
            ParsedLine::List { prefix } => ControlOperation::List { prefix },
            ParsedLine::Dispatch { name, arguments } => match self.registry.kind(&name) {
                Some(EntryKind::Variable) if arguments.is_empty() => ControlOperation::Get { name },
                Some(EntryKind::Variable) if arguments == ["?".to_owned()] => {
                    ControlOperation::Describe { name }
                }
                Some(EntryKind::Variable) if arguments.len() == 1 => ControlOperation::Set {
                    name,
                    value: arguments[0].clone(),
                    source: ValueSource::Session,
                },
                Some(EntryKind::Variable) => {
                    return Err(ControlError::InvalidSyntax(
                        "variable shorthand accepts at most one value; quote text containing spaces"
                            .to_owned(),
                    ));
                }
                Some(EntryKind::Command) => ControlOperation::Invoke { name, arguments },
                None => return Err(ControlError::NotFound(name)),
            },
        })
    }

    fn check_entry(
        &self,
        principal: &Principal,
        entry: &EntrySnapshot,
        policy: ControlPolicy,
    ) -> Result<(), ControlError> {
        match entry {
            EntrySnapshot::Variable(variable) => policy.check(
                principal,
                variable.spec.read_permission,
                variable.spec.flags,
            ),
            EntrySnapshot::Command(command) => {
                policy.check(principal, command.permission, command.flags)
            }
        }
    }

    fn sanitize_history(&self, line: &str) -> String {
        let tokens = split_args(line).unwrap_or_else(|_| {
            line.split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        });
        let name = match tokens.as_slice() {
            [builtin, name, ..]
                if matches!(
                    builtin.as_str(),
                    "get" | "set" | "reset" | "save" | "describe"
                ) =>
            {
                name.as_str()
            }
            [name, ..] => name.as_str(),
            [] => return line.to_owned(),
        };
        if self.registry.is_sensitive(name) {
            format!("{name} <redacted>")
        } else {
            line.to_owned()
        }
    }

    fn sensitive_operation(&self, operation: &ControlOperation) -> bool {
        match operation {
            ControlOperation::ExecuteLine(line) => {
                let tokens = split_args(line)
                    .unwrap_or_else(|_| line.split_whitespace().map(str::to_owned).collect());
                let index = usize::from(tokens.first().is_some_and(|name| {
                    matches!(name.as_str(), "get" | "set" | "reset" | "save" | "describe")
                }));
                tokens
                    .get(index)
                    .is_some_and(|name| self.registry.is_sensitive(name))
            }
            ControlOperation::Get { name }
            | ControlOperation::Set { name, .. }
            | ControlOperation::Reset { name, .. }
            | ControlOperation::Save { name }
            | ControlOperation::Describe { name }
            | ControlOperation::Invoke { name, .. } => self.registry.is_sensitive(name),
            ControlOperation::List { .. } => false,
        }
    }

    fn policy(&self) -> ControlPolicy<'_> {
        ControlPolicy {
            build_mode: self.config.build_mode,
            remote_enabled: self.config.remote_enabled,
            authorizer: &self.authorizer,
        }
    }

    fn push_event(&mut self, kind: ControlEventKind) {
        if self.config.max_events == 0 {
            return;
        }
        let sequence = self.next_sequence();
        self.events.push_back(ControlEvent { sequence, kind });
        while self.events.len() > self.config.max_events {
            self.events.pop_front();
        }
    }

    fn push_history(&mut self, entry: HistoryEntry) {
        if self.config.max_history_entries == 0 {
            return;
        }
        self.history.push_back(entry);
        while self.history.len() > self.config.max_history_entries {
            self.history.pop_front();
        }
    }

    fn next_sequence(&mut self) -> u64 {
        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.saturating_add(1);
        sequence
    }
}

fn validate_request_source(principal: &Principal, source: ValueSource) -> Result<(), ControlError> {
    if source == ValueSource::Session {
        return Ok(());
    }
    if principal.origin != PrincipalOrigin::Internal {
        return Err(ControlError::PermissionDenied(
            "interactive control requests may only modify the Session layer".to_owned(),
        ));
    }
    validate_host_source(source)
}

fn validate_host_source(source: ValueSource) -> Result<(), ControlError> {
    if matches!(source, ValueSource::Default | ValueSource::CodeOverride) {
        return Err(ControlError::InvalidPersistence(format!(
            "the {source:?} layer is owned by registration or observed-state publishing"
        )));
    }
    Ok(())
}

fn describe_entry(entry: &EntrySnapshot) -> String {
    match entry {
        EntrySnapshot::Variable(variable) if variable.spec.flags.sensitive => format!(
            "{} ({}) = <redacted>\n{}",
            variable.spec.name,
            variable.spec.kind(),
            variable.spec.description
        ),
        EntrySnapshot::Variable(variable) => format!(
            "{} ({}) = {}\n{}",
            variable.spec.name,
            variable.spec.kind(),
            variable.value.display_text(),
            variable.spec.description
        ),
        EntrySnapshot::Command(command) => {
            let arguments = command
                .arguments
                .iter()
                .map(|argument| {
                    if argument.required {
                        format!("<{}:{}>", argument.name, argument.kind)
                    } else {
                        format!("[{}:{}]", argument.name, argument.kind)
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");
            format!("{} {}\n{}", command.name, arguments, command.description)
        }
    }
}

fn builtin_entry(name: &str) -> Option<EntrySnapshot> {
    builtin_entries(name)
        .into_iter()
        .find(|entry| entry.name() == name)
}

fn builtin_entries(prefix: &str) -> Vec<EntrySnapshot> {
    let remote = EntryFlags::default().allow_remote();
    let string = ValueKind::Text;
    [
        CommandSpec::new("describe")
            .with_description("Describe a registered variable or command")
            .with_argument(ArgumentSpec::required("name", string))
            .with_permission(Permission::Read)
            .with_flags(remote),
        CommandSpec::new("get")
            .with_description("Read the current value of a variable")
            .with_argument(ArgumentSpec::required("name", string))
            .with_permission(Permission::Read)
            .with_flags(remote),
        CommandSpec::new("help")
            .with_description("List controls or describe one control")
            .with_argument(ArgumentSpec::optional("name", string))
            .with_permission(Permission::Read)
            .with_flags(remote),
        CommandSpec::new("list")
            .with_description("List all visible system variables and commands")
            .with_argument(ArgumentSpec::optional("prefix", string))
            .with_permission(Permission::Read)
            .with_flags(remote),
        CommandSpec::new("reset")
            .with_description("Reset a variable's session value")
            .with_argument(ArgumentSpec::required("name", string))
            .with_flags(remote),
        CommandSpec::new("save")
            .with_description("Commit a variable to its persistent layer")
            .with_argument(ArgumentSpec::required("name", string))
            .with_flags(remote),
        CommandSpec::new("set")
            .with_description("Set a variable in the session layer")
            .with_argument(ArgumentSpec::required("name", string))
            .with_argument(ArgumentSpec::variadic("value", string))
            .with_flags(remote),
    ]
    .into_iter()
    .filter(|command| command.name.starts_with(prefix))
    .map(EntrySnapshot::Command)
    .collect()
}

fn variable_response(name: String, snapshot: VariableSnapshot) -> (ControlPayload, String, bool) {
    if snapshot.spec.flags.sensitive {
        (
            ControlPayload::None,
            format!("{name} = <redacted> ({:?})", snapshot.source),
            false,
        )
    } else {
        let message = format!(
            "{} = {} ({:?})",
            name,
            snapshot.value.display_text(),
            snapshot.source
        );
        (ControlPayload::Variable(snapshot.into()), message, false)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::control::{
        ArgumentSpec, CommandOutput, CommandSpec, ControlStatus, EntryFlags, Permission,
        ValueConstraints, ValueKind, VariableSpec,
    };

    fn developer() -> Principal {
        Principal::local("developer", Permission::Admin)
    }

    #[test]
    fn variable_layers_restore_the_previous_effective_value() {
        let mut service = ControlService::default();
        service
            .registry_mut()
            .register_variable(
                VariableSpec::new("render.scale", 1.0_f64)
                    .with_constraints(ValueConstraints::numeric_range(0.25, 2.0)),
            )
            .unwrap();

        service
            .set_layer("render.scale", "1.5", ValueSource::Project)
            .unwrap();
        service.execute_line(developer(), "local", "render.scale 2.0");
        assert_eq!(
            service.registry().variable("render.scale").unwrap().value,
            ControlValue::Float(2.0)
        );
        service.execute_line(developer(), "local", "reset render.scale");
        let variable = service.registry().variable("render.scale").unwrap();
        assert_eq!(variable.value, ControlValue::Float(1.5));
        assert_eq!(variable.source, ValueSource::Project);
    }

    #[test]
    fn observed_variables_are_read_only_but_publishable_by_the_host() {
        let mut service = ControlService::default();
        service
            .registry_mut()
            .register_variable(VariableSpec::observed("app.fps", 0.0_f64))
            .unwrap();
        let denied = service.execute_line(developer(), "local", "app.fps 60");
        assert_eq!(denied.status, ControlStatus::Failed);
        service.publish_observed("app.fps", 59.5_f64).unwrap();
        assert_eq!(
            service.registry().variable("app.fps").unwrap().value,
            ControlValue::Float(59.5)
        );
    }

    #[test]
    fn commands_receive_typed_arguments_and_target() {
        let observed = Arc::new(Mutex::new(None));
        let captured = observed.clone();
        let mut service = ControlService::default();
        service
            .registry_mut()
            .register_command(
                CommandSpec::new("blueprint.pause")
                    .with_argument(ArgumentSpec::required("delay", ValueKind::Float)),
                move |invocation| {
                    *captured.lock().unwrap() =
                        Some((invocation.target.clone(), invocation.arguments.clone()));
                    Ok(CommandOutput::completed("paused"))
                },
            )
            .unwrap();

        let response = service.execute_line(developer(), "world:7", "blueprint.pause 0.25");
        assert_eq!(response.status, ControlStatus::Succeeded);
        assert_eq!(
            *observed.lock().unwrap(),
            Some(("world:7".to_owned(), vec![ControlValue::Float(0.25)]))
        );
    }

    #[test]
    fn list_catalog_includes_registered_entries_and_builtin_commands() {
        let mut service = ControlService::default();
        service
            .registry_mut()
            .register_variable(
                VariableSpec::new("render.vsync", true)
                    .with_description("Synchronize presentation"),
            )
            .unwrap();
        service
            .registry_mut()
            .register_variable(
                VariableSpec::new("remote.token", "secret")
                    .with_flags(EntryFlags::default().sensitive()),
            )
            .unwrap();
        service
            .registry_mut()
            .register_command(
                CommandSpec::new("render.reload").with_description("Reload rendering resources"),
                |_| Ok(CommandOutput::completed("reloaded")),
            )
            .unwrap();

        let response = service.execute_line(developer(), "local", "list");
        let ControlPayload::Entries(entries) = response.payload else {
            panic!("list must return a structured catalog");
        };
        assert!(
            entries
                .windows(2)
                .all(|pair| pair[0].name() < pair[1].name())
        );
        assert!(entries.iter().any(|entry| entry.name() == "render.vsync"));
        assert!(entries.iter().any(|entry| entry.name() == "render.reload"));
        assert!(entries.iter().any(|entry| entry.name() == "list"));
        assert!(entries.iter().any(|entry| entry.name() == "help"));
        assert!(!entries.iter().any(|entry| entry.name() == "remote.token"));
        assert!(response.message.starts_with("1 variables, 8 commands\n"));

        let help = service.execute_line(developer(), "local", "help list");
        assert_eq!(help.status, ControlStatus::Succeeded);
        assert!(help.message.contains("List all visible system variables"));
    }

    #[test]
    fn list_catalog_respects_prefix_and_principal_permissions() {
        let mut service = ControlService::default();
        let reader = Principal::local("observer", Permission::Read);

        let response = service.execute_line(reader, "local", "list s");
        let ControlPayload::Entries(entries) = response.payload else {
            panic!("list must return entries");
        };
        assert!(
            entries.is_empty(),
            "reader must not discover write builtins"
        );
        assert_eq!(response.message, "0 variables, 0 commands");

        let response = service.execute_line(developer(), "local", "list s");
        let ControlPayload::Entries(entries) = response.payload else {
            panic!("list must return entries");
        };
        assert_eq!(
            entries
                .iter()
                .map(super::super::ControlEntryView::name)
                .collect::<Vec<_>>(),
            ["save", "set"]
        );
    }

    #[test]
    fn remote_access_is_disabled_and_then_requires_an_entry_allowlist() {
        let mut service = ControlService::new(ControlConfig {
            remote_enabled: true,
            ..ControlConfig::default()
        });
        service
            .registry_mut()
            .register_variable(VariableSpec::new("app.local", true))
            .unwrap();
        service
            .registry_mut()
            .register_variable(
                VariableSpec::new("app.remote", true)
                    .with_flags(EntryFlags::default().allow_remote()),
            )
            .unwrap();
        let remote = Principal::remote("qa", Permission::Operate);
        assert_eq!(
            service
                .execute_line(remote.clone(), "local", "app.local")
                .status,
            ControlStatus::Failed
        );
        assert_eq!(
            service.execute_line(remote, "local", "app.remote").status,
            ControlStatus::Succeeded
        );
    }

    #[test]
    fn queued_requests_are_processed_at_the_service_safe_point() {
        let mut service = ControlService::default();
        service
            .registry_mut()
            .register_variable(VariableSpec::new("ui.scale", 1.0_f64))
            .unwrap();
        let handle = service.handle();
        let id = handle
            .submit(
                developer(),
                "local",
                ControlOperation::ExecuteLine("ui.scale 1.25".to_owned()),
            )
            .unwrap();
        assert_eq!(service.process_pending()[0].request_id, id);
        assert_eq!(
            service.registry().variable("ui.scale").unwrap().value,
            ControlValue::Float(1.25)
        );
    }

    #[test]
    fn queue_limits_cancellation_and_tick_budgets_preserve_pending_work() {
        let mut service = ControlService::new(ControlConfig {
            max_queued_requests: 2,
            max_request_bytes: 1024,
            ..ControlConfig::default()
        });
        service
            .registry_mut()
            .register_variable(VariableSpec::new("flag", false))
            .unwrap();
        let handle = service.handle();
        let first = handle
            .submit_cancellable(
                developer(),
                "local",
                ControlOperation::ExecuteLine("flag true".into()),
            )
            .unwrap();
        let second = handle
            .submit(
                developer(),
                "local",
                ControlOperation::Get {
                    name: "flag".into(),
                },
            )
            .unwrap();
        assert_eq!(
            handle.submit(
                developer(),
                "local",
                ControlOperation::List {
                    prefix: String::new()
                }
            ),
            Err(ControlError::QueueFull)
        );
        first.cancel();
        assert!(
            service
                .process_pending_with_budget(2, std::time::Duration::ZERO)
                .is_empty()
        );
        let response = service.process_pending_with_budget(1, std::time::Duration::from_secs(1));
        assert_eq!(response[0].error, Some(ControlError::Cancelled));
        assert_eq!(
            service.registry().variable("flag").unwrap().value,
            ControlValue::Bool(false)
        );
        assert_eq!(
            service.process_pending_with_budget(1, std::time::Duration::from_secs(1))[0].request_id,
            second
        );
        assert_eq!(handle.queued_bytes.load(Ordering::Relaxed), 0);
        assert_eq!(
            handle.submit(
                developer(),
                "local",
                ControlOperation::ExecuteLine("x".repeat(2048))
            ),
            Err(ControlError::RequestTooLarge)
        );
        let response = service.execute_line(developer(), "local", "x".repeat(2048));
        assert_eq!(response.error, Some(ControlError::RequestTooLarge));
        assert_eq!(service.history().count(), 0);
        drop(service);
        assert_eq!(
            handle.submit(
                developer(),
                "local",
                ControlOperation::List {
                    prefix: String::new()
                }
            ),
            Err(ControlError::Disconnected)
        );
        assert_eq!(handle.queued_bytes.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn aggregate_queue_bytes_are_bounded_and_released() {
        let request = ControlRequest {
            id: RequestId(0),
            principal: developer(),
            target: "local".into(),
            operation: ControlOperation::List {
                prefix: String::new(),
            },
        };
        let mut service = ControlService::new(ControlConfig {
            max_queued_bytes: request_bytes(&request),
            ..ControlConfig::default()
        });
        let handle = service.handle();
        handle
            .submit(developer(), "local", request.operation.clone())
            .unwrap();
        assert_eq!(
            handle.submit(developer(), "local", request.operation.clone()),
            Err(ControlError::QueueFull)
        );
        assert_eq!(
            service
                .process_pending_with_budget(1, std::time::Duration::from_secs(1))
                .len(),
            1
        );
        handle
            .submit(developer(), "local", request.operation)
            .unwrap();
        drop(service);
        assert_eq!(handle.queued_bytes.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn sensitive_values_are_redacted_from_history() {
        let mut service = ControlService::default();
        service
            .registry_mut()
            .register_variable(
                VariableSpec::new("remote.token", "").with_flags(EntryFlags::default().sensitive()),
            )
            .unwrap();
        let response = service.execute_line(developer(), "local", "set remote.token secret-value");
        assert_eq!(response.payload, ControlPayload::None);
        assert_eq!(response.message, "remote.token = <redacted> (Session)");
        assert_eq!(
            service.history().next().unwrap().line,
            "remote.token <redacted>"
        );
        service.execute_line(developer(), "local", "remote.token \"unterminated");
        assert_eq!(
            service.history().last().unwrap().line,
            "remote.token <redacted>"
        );
        assert!(service.drain_events().all(|event| {
            !matches!(event.kind, ControlEventKind::VariableChanged(change) if change.name == "remote.token")
        }));
    }

    #[test]
    fn sensitive_data_never_enters_public_payloads_errors_or_events() {
        use super::super::{ControlEntryView, ControlValueView};
        let mut service = ControlService::default();
        service
            .registry_mut()
            .register_variable(
                VariableSpec::new("auth.token", "sentinel-default")
                    .with_constraints(ValueConstraints::choices([
                        "sentinel-default",
                        "sentinel-session",
                    ]))
                    .with_flags(EntryFlags::default().sensitive()),
            )
            .unwrap();
        service
            .set_layer("auth.token", "sentinel-session", ValueSource::Session)
            .unwrap();
        let described = service.execute_line(developer(), "local", "describe auth.token");
        let ControlPayload::Entry(ControlEntryView::Variable(view)) = &described.payload else {
            panic!("expected variable view")
        };
        assert_eq!(view.spec.default, ControlValueView::Redacted);
        assert_eq!(view.value, ControlValueView::Redacted);
        assert!(view.spec.constraints.is_none());
        assert!(
            view.layers
                .iter()
                .all(|(_, value)| *value == ControlValueView::Redacted)
        );
        let saved = service.execute_line(developer(), "local", "save auth.token");
        assert_eq!(saved.status, ControlStatus::Failed);
        assert_eq!(saved.error, Some(ControlError::Redacted));
        let failed = service.execute_line(developer(), "local", "set auth.token sentinel-invalid");
        assert_eq!(failed.error, Some(ControlError::Redacted));
        let malformed =
            service.execute_line(developer(), "local", "auth.token \"sentinel-unterminated");
        assert_eq!(malformed.error, Some(ControlError::Redacted));
        service
            .registry_mut()
            .register_command(
                CommandSpec::new("auth.fail").with_flags(EntryFlags::default().sensitive()),
                |_| Err(ControlError::InvalidSyntax("sentinel-handler-error".into())),
            )
            .unwrap();
        let command = service.execute_line(developer(), "local", "auth.fail");
        assert_eq!(command.error, Some(ControlError::Redacted));
        let events: Vec<_> = service.drain_events().collect();
        let history: Vec<_> = service.history().collect();
        let public = format!(
            "{described:?}{saved:?}{failed:?}{malformed:?}{command:?}{events:?}{history:?}"
        );
        assert!(
            !public.contains("sentinel-"),
            "sensitive value leaked: {public}"
        );
        assert!(
            events
                .iter()
                .all(|event| !matches!(event.kind, ControlEventKind::VariableChanged(_)))
        );
        assert_eq!(
            service.registry().variable("auth.token").unwrap().value,
            ControlValue::Text("sentinel-session".into())
        );
    }

    #[test]
    fn read_permission_does_not_grant_variable_writes() {
        let mut service = ControlService::default();
        service
            .registry_mut()
            .register_variable(VariableSpec::new("app.enabled", true))
            .unwrap();
        let reader = Principal::local("observer", Permission::Read);
        assert_eq!(
            service
                .execute_line(reader.clone(), "local", "app.enabled")
                .status,
            ControlStatus::Succeeded
        );
        assert_eq!(
            service
                .execute_line(reader, "local", "app.enabled false")
                .status,
            ControlStatus::Failed
        );
    }

    #[test]
    fn interactive_requests_cannot_spoof_host_owned_layers() {
        let mut service = ControlService::default();
        service
            .registry_mut()
            .register_setting(VariableSpec::new("render.scale", 1.0_f64))
            .unwrap();

        let denied = service.request(
            developer(),
            "local",
            ControlOperation::Set {
                name: "render.scale".to_owned(),
                value: "1.5".to_owned(),
                source: ValueSource::Project,
            },
        );
        assert_eq!(denied.status, ControlStatus::Failed);
        assert_eq!(
            service.registry().setting("render.scale").unwrap().source,
            ValueSource::Default
        );

        let allowed = service.request(
            Principal::internal("project-loader"),
            "local",
            ControlOperation::Set {
                name: "render.scale".to_owned(),
                value: "1.5".to_owned(),
                source: ValueSource::Project,
            },
        );
        assert_eq!(allowed.status, ControlStatus::Succeeded);
    }

    #[test]
    fn persistent_settings_round_trip_through_a_storage_neutral_snapshot() {
        let spec =
            VariableSpec::new("render.quality", "high").with_persistence(Persistence::Project);
        let mut source = ControlService::default();
        source
            .registry_mut()
            .register_setting(spec.clone())
            .unwrap();
        assert_eq!(
            source
                .execute_line(developer(), "local", "render.quality medium")
                .status,
            ControlStatus::Succeeded
        );
        assert_eq!(
            source
                .execute_line(developer(), "local", "save render.quality")
                .status,
            ControlStatus::Succeeded
        );

        let snapshot = source.export_settings(Persistence::Project).unwrap();
        let encoded = serde_json::to_string(&snapshot).unwrap();
        let decoded: SettingsSnapshot = serde_json::from_str(&encoded).unwrap();

        let mut destination = ControlService::default();
        destination.registry_mut().register_setting(spec).unwrap();
        let report = destination.import_settings(&decoded).unwrap();

        assert_eq!(report.applied, 1);
        let restored = destination.registry().setting("render.quality").unwrap();
        assert_eq!(restored.value, ControlValue::Text("medium".to_owned()));
        assert_eq!(restored.source, ValueSource::Project);
    }

    #[test]
    fn settings_import_validates_the_whole_document_before_applying() {
        let first =
            VariableSpec::new("render.scale", 1.0_f64).with_persistence(Persistence::Project);
        let second =
            VariableSpec::new("render.quality", "high").with_persistence(Persistence::Project);
        let snapshot = SettingsSnapshot::new(
            Persistence::Project,
            vec![
                crate::control::PersistedSetting {
                    id: first.id,
                    name: first.name.clone(),
                    value: ControlValue::Float(1.5),
                },
                crate::control::PersistedSetting {
                    id: second.id,
                    name: second.name.clone(),
                    value: ControlValue::Integer(7),
                },
            ],
        );
        let mut service = ControlService::default();
        service.registry_mut().register_setting(first).unwrap();
        service.registry_mut().register_setting(second).unwrap();

        assert!(service.import_settings(&snapshot).is_err());
        assert_eq!(
            service.registry().setting("render.scale").unwrap().source,
            ValueSource::Default
        );
    }

    #[test]
    fn unknown_persisted_settings_are_reported_and_ignored() {
        let unknown = VariableSpec::new("plugin.removed", true);
        let snapshot = SettingsSnapshot::new(
            Persistence::User,
            vec![crate::control::PersistedSetting {
                id: unknown.id,
                name: unknown.name,
                value: ControlValue::Bool(false),
            }],
        );
        let mut service = ControlService::default();

        let report = service.import_settings(&snapshot).unwrap();

        assert_eq!(report.applied, 0);
        assert_eq!(report.ignored_names, ["plugin.removed"]);
    }
}
