use std::collections::VecDeque;

use cell_core::control::{
    CommandState, ControlEntryView as EntrySnapshot, ControlEvent, ControlEventKind,
    ControlOperation, ControlPayload, ControlResponse, ControlService, ControlStatus, Principal,
    RequestId,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleLineKind {
    Input,
    Success,
    Pending,
    Error,
    Event,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConsoleLine {
    pub sequence: u64,
    pub kind: ConsoleLineKind,
    pub text: String,
    pub request_id: Option<RequestId>,
    pub task_id: Option<u64>,
    pub progress: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConsoleSessionConfig {
    pub max_input_history: usize,
    pub max_output_lines: usize,
}

impl Default for ConsoleSessionConfig {
    fn default() -> Self {
        Self {
            max_input_history: 256,
            max_output_lines: 2_048,
        }
    }
}

pub struct ConsoleSession {
    target: String,
    config: ConsoleSessionConfig,
    input_history: VecDeque<String>,
    history_cursor: Option<usize>,
    output: VecDeque<ConsoleLine>,
    seen_responses: VecDeque<RequestId>,
    next_sequence: u64,
}

impl Default for ConsoleSession {
    fn default() -> Self {
        Self::new("local", ConsoleSessionConfig::default())
    }
}

impl ConsoleSession {
    pub fn new(target: impl Into<String>, config: ConsoleSessionConfig) -> Self {
        Self {
            target: target.into(),
            config,
            input_history: VecDeque::new(),
            history_cursor: None,
            output: VecDeque::new(),
            seen_responses: VecDeque::new(),
            next_sequence: 1,
        }
    }

    pub fn target(&self) -> &str {
        &self.target
    }

    pub fn set_target(&mut self, target: impl Into<String>) {
        self.target = target.into();
        self.history_cursor = None;
    }

    pub fn input_history(&self) -> impl Iterator<Item = &str> {
        self.input_history.iter().map(String::as_str)
    }

    pub fn output(&self) -> impl Iterator<Item = &ConsoleLine> {
        self.output.iter()
    }

    pub fn clear_output(&mut self) {
        self.output.clear();
        self.seen_responses.clear();
    }

    pub fn previous_input(&mut self) -> Option<String> {
        if self.input_history.is_empty() {
            return None;
        }
        let index = self
            .history_cursor
            .map_or(self.input_history.len() - 1, |index| {
                index.saturating_sub(1)
            });
        self.history_cursor = Some(index);
        self.input_history.get(index).cloned()
    }

    pub fn next_input(&mut self) -> Option<String> {
        let index = self.history_cursor?;
        if index + 1 >= self.input_history.len() {
            self.history_cursor = None;
            return Some(String::new());
        }
        let next = index + 1;
        self.history_cursor = Some(next);
        self.input_history.get(next).cloned()
    }

    pub fn search<'a>(
        &'a self,
        query: &'a str,
        kinds: &'a [ConsoleLineKind],
    ) -> impl Iterator<Item = &'a ConsoleLine> + 'a {
        let normalized = query.to_lowercase();
        self.output.iter().filter(move |line| {
            (kinds.is_empty() || kinds.contains(&line.kind))
                && line.text.to_lowercase().contains(&normalized)
        })
    }

    pub fn submit_local(
        &mut self,
        service: &mut ControlService,
        principal: Principal,
        line: impl Into<String>,
    ) -> ControlResponse {
        let response = service.execute_line(principal, self.target.clone(), line.into());
        if let Some(sanitized) = service
            .history()
            .find(|entry| entry.request_id == response.request_id)
            .map(|entry| entry.line.clone())
        {
            self.push_input(sanitized.clone());
            self.push_line(
                ConsoleLineKind::Input,
                sanitized,
                Some(response.request_id),
                None,
            );
        }
        self.ingest_response(&response);
        response
    }

    /// Records a command implemented by the current frontend rather than Core.
    ///
    /// Frontend commands must remain presentation-only, such as clearing a
    /// terminal or toggling a session-local statistics overlay.
    pub fn record_frontend_command(
        &mut self,
        line: impl Into<String>,
        outcome: Result<String, String>,
    ) {
        let line = line.into();
        self.push_input(line.clone());
        self.push_line(ConsoleLineKind::Input, line, None, None);
        let (kind, message) = match outcome {
            Ok(message) => (ConsoleLineKind::Success, message),
            Err(message) => (ConsoleLineKind::Error, message),
        };
        if !message.is_empty() {
            self.push_line(kind, message, None, None);
        }
    }

    pub fn complete_local(
        &mut self,
        service: &mut ControlService,
        principal: Principal,
        prefix: impl Into<String>,
    ) -> Vec<EntrySnapshot> {
        let response = service.request(
            principal,
            self.target.clone(),
            ControlOperation::List {
                prefix: prefix.into(),
            },
        );
        match response.payload {
            ControlPayload::Entries(entries) => entries,
            _ => {
                self.ingest_response(&response);
                Vec::new()
            }
        }
    }

    pub fn ingest_response(&mut self, response: &ControlResponse) -> bool {
        if self.seen_responses.contains(&response.request_id) {
            return false;
        }
        self.seen_responses.push_back(response.request_id);
        while self.seen_responses.len() > self.config.max_output_lines.max(1) {
            self.seen_responses.pop_front();
        }

        let kind = match response.status {
            ControlStatus::Succeeded => ConsoleLineKind::Success,
            ControlStatus::Accepted => ConsoleLineKind::Pending,
            ControlStatus::Failed => ConsoleLineKind::Error,
        };
        let task_id = match &response.payload {
            ControlPayload::Command(output) => match output.state {
                CommandState::Accepted { task_id } => Some(task_id),
                CommandState::Completed => None,
            },
            _ => None,
        };
        if let ControlPayload::Entries(entries) = &response.payload {
            if let Some(summary) = response.message.lines().next()
                && !summary.is_empty()
            {
                self.push_line(kind, summary.to_owned(), Some(response.request_id), None);
            }
            for entry in entries {
                self.push_line(
                    kind,
                    catalog_entry_text(entry),
                    Some(response.request_id),
                    None,
                );
            }
            return true;
        }
        if !response.message.is_empty() {
            self.push_line(
                kind,
                response.message.clone(),
                Some(response.request_id),
                task_id,
            );
        }
        true
    }

    /// Projects one Core event into the stable Console presentation model.
    /// Response events are deduplicated against synchronous `submit_local` calls.
    pub fn ingest_event(&mut self, event: &ControlEvent) -> bool {
        match &event.kind {
            ControlEventKind::Response(response) => self.ingest_response(response),
            ControlEventKind::VariableChanged(change) => {
                self.push_line(
                    ConsoleLineKind::Event,
                    format!(
                        "{} {} → {}",
                        change.name,
                        change.old_value.display_text(),
                        change.new_value.display_text()
                    ),
                    None,
                    None,
                );
                true
            }
            ControlEventKind::TaskProgress {
                task_id,
                progress,
                message,
            } => {
                let progress = progress.clamp(0.0, 1.0);
                if let Some(line) = self
                    .output
                    .iter_mut()
                    .rev()
                    .find(|line| line.task_id == Some(*task_id))
                {
                    line.kind = ConsoleLineKind::Pending;
                    line.text = message.clone();
                    line.progress = Some(progress);
                } else {
                    self.push_line_with_progress(
                        ConsoleLineKind::Pending,
                        message.clone(),
                        None,
                        Some(*task_id),
                        Some(progress),
                    );
                }
                true
            }
            ControlEventKind::TaskCompleted { task_id, result } => {
                let (kind, text, progress) = match result {
                    Ok(message) => (ConsoleLineKind::Success, message.clone(), Some(1.0)),
                    Err(error) => (ConsoleLineKind::Error, error.to_string(), None),
                };
                if let Some(line) = self
                    .output
                    .iter_mut()
                    .rev()
                    .find(|line| line.task_id == Some(*task_id))
                {
                    line.kind = kind;
                    line.text = text;
                    line.progress = progress;
                } else {
                    self.push_line_with_progress(kind, text, None, Some(*task_id), progress);
                }
                true
            }
        }
    }

    pub fn push_event(&mut self, text: impl Into<String>) {
        self.push_line(ConsoleLineKind::Event, text.into(), None, None);
    }

    fn push_input(&mut self, line: String) {
        self.history_cursor = None;
        if self.config.max_input_history == 0 {
            return;
        }
        if self.input_history.back() != Some(&line) {
            self.input_history.push_back(line);
        }
        while self.input_history.len() > self.config.max_input_history {
            self.input_history.pop_front();
        }
    }

    fn push_line(
        &mut self,
        kind: ConsoleLineKind,
        text: String,
        request_id: Option<RequestId>,
        task_id: Option<u64>,
    ) {
        self.push_line_with_progress(kind, text, request_id, task_id, None);
    }

    fn push_line_with_progress(
        &mut self,
        kind: ConsoleLineKind,
        text: String,
        request_id: Option<RequestId>,
        task_id: Option<u64>,
        progress: Option<f32>,
    ) {
        if self.config.max_output_lines == 0 {
            return;
        }
        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.saturating_add(1);
        self.output.push_back(ConsoleLine {
            sequence,
            kind,
            text,
            request_id,
            task_id,
            progress,
        });
        while self.output.len() > self.config.max_output_lines {
            self.output.pop_front();
        }
    }
}

fn catalog_entry_text(entry: &EntrySnapshot) -> String {
    match entry {
        EntrySnapshot::Variable(variable) => {
            let description = if variable.spec.description.is_empty() {
                String::new()
            } else {
                format!(" — {}", variable.spec.description)
            };
            format!(
                "{}  [variable · {}] = {}{}",
                variable.spec.name,
                variable.spec.kind(),
                variable.value.display_text(),
                description
            )
        }
        EntrySnapshot::Command(command) => {
            let arguments = command
                .arguments
                .iter()
                .map(|argument| {
                    let suffix = if argument.variadic { "..." } else { "" };
                    if argument.required {
                        format!("<{}:{}{}>", argument.name, argument.kind, suffix)
                    } else {
                        format!("[{}:{}{}]", argument.name, argument.kind, suffix)
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");
            let description = if command.description.is_empty() {
                String::new()
            } else {
                format!(" — {}", command.description)
            };
            if arguments.is_empty() {
                format!("{}  [command]{}", command.name, description)
            } else {
                format!("{} {}  [command]{}", command.name, arguments, description)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use cell_core::control::{
        CommandOutput, CommandSpec, ControlService, EntryFlags, Permission, Principal, VariableSpec,
    };

    use super::*;

    fn developer() -> Principal {
        Principal::local("console-test", Permission::Admin)
    }

    #[test]
    fn session_uses_core_redaction_for_input_history() {
        let mut service = ControlService::default();
        service
            .registry_mut()
            .register_variable(
                VariableSpec::new("remote.token", "").with_flags(EntryFlags::default().sensitive()),
            )
            .unwrap();
        let mut session = ConsoleSession::default();

        session.submit_local(&mut service, developer(), "remote.token top-secret");

        assert_eq!(
            session.input_history().collect::<Vec<_>>(),
            ["remote.token <redacted>"]
        );
        assert!(
            session
                .output()
                .all(|line| !line.text.contains("top-secret"))
        );
    }

    #[test]
    fn history_navigation_search_and_capacity_are_deterministic() {
        let mut service = ControlService::default();
        let mut session = ConsoleSession::new(
            "local",
            ConsoleSessionConfig {
                max_input_history: 2,
                max_output_lines: 3,
            },
        );

        for line in ["help", "list console", "describe missing"] {
            session.submit_local(&mut service, developer(), line);
        }

        assert_eq!(
            session.input_history().collect::<Vec<_>>(),
            ["list console", "describe missing"]
        );
        assert_eq!(
            session.previous_input().as_deref(),
            Some("describe missing")
        );
        assert_eq!(session.previous_input().as_deref(), Some("list console"));
        assert_eq!(session.next_input().as_deref(), Some("describe missing"));
        assert!(session.output().count() <= 3);
        assert!(session.search("unknown", &[ConsoleLineKind::Error]).count() <= 1);
    }

    #[test]
    fn core_events_update_tasks_without_duplicating_responses() {
        let mut service = ControlService::default();
        service
            .registry_mut()
            .register_command(CommandSpec::new("render.reload_shaders"), |_| {
                Ok(CommandOutput::accepted(7, "shader compilation queued"))
            })
            .unwrap();
        let mut session = ConsoleSession::default();

        session.submit_local(&mut service, developer(), "render.reload_shaders");
        service.report_task_progress(7, 0.68, "compiling shaders");
        service.complete_task(7, Ok("shader compilation complete".to_owned()));
        for event in service.drain_events() {
            session.ingest_event(&event);
        }

        let task_lines = session
            .output()
            .filter(|line| line.task_id == Some(7))
            .collect::<Vec<_>>();
        assert_eq!(task_lines.len(), 1);
        assert_eq!(task_lines[0].kind, ConsoleLineKind::Success);
        assert_eq!(task_lines[0].progress, Some(1.0));
        assert_eq!(task_lines[0].text, "shader compilation complete");
    }

    #[test]
    fn frontend_commands_participate_in_history_and_output() {
        let mut session = ConsoleSession::default();

        session.record_frontend_command("stat fps", Ok("STAT FPS enabled".to_owned()));

        assert_eq!(session.previous_input().as_deref(), Some("stat fps"));
        let lines = session.output().collect::<Vec<_>>();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].kind, ConsoleLineKind::Input);
        assert_eq!(lines[1].kind, ConsoleLineKind::Success);
    }

    #[test]
    fn local_completion_includes_core_builtin_catalog_commands() {
        let mut service = ControlService::default();
        let mut session = ConsoleSession::default();

        let entries = session.complete_local(&mut service, developer(), "li");

        assert_eq!(
            entries.iter().map(EntrySnapshot::name).collect::<Vec<_>>(),
            ["list"]
        );
    }

    #[test]
    fn list_response_projects_each_catalog_entry_to_its_own_console_row() {
        let mut service = ControlService::default();
        service
            .registry_mut()
            .register_variable(
                VariableSpec::new("render.vsync", true)
                    .with_description("Synchronize presentation"),
            )
            .unwrap();
        let mut session = ConsoleSession::default();

        session.submit_local(&mut service, developer(), "list");

        let lines = session
            .output()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>();
        assert!(lines.contains(&"1 variables, 7 commands"));
        assert!(
            lines
                .iter()
                .any(|line| { line.starts_with("render.vsync  [variable · bool] = true") })
        );
        assert!(
            lines
                .iter()
                .any(|line| { line.starts_with("list [prefix:text]  [command]") })
        );
    }
}
