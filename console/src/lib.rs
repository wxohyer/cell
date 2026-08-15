use std::collections::VecDeque;

use cell_core::control::{
    ControlOperation, ControlPayload, ControlResponse, ControlService, ControlStatus,
    EntrySnapshot, Principal,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleLineKind {
    Input,
    Success,
    Pending,
    Error,
    Event,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleLine {
    pub sequence: u64,
    pub kind: ConsoleLineKind,
    pub text: String,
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
            self.push_line(ConsoleLineKind::Input, sanitized);
        }
        self.ingest_response(&response);
        response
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

    pub fn ingest_response(&mut self, response: &ControlResponse) {
        let kind = match response.status {
            ControlStatus::Succeeded => ConsoleLineKind::Success,
            ControlStatus::Accepted => ConsoleLineKind::Pending,
            ControlStatus::Failed => ConsoleLineKind::Error,
        };
        if !response.message.is_empty() {
            self.push_line(kind, response.message.clone());
        }
    }

    pub fn push_event(&mut self, text: impl Into<String>) {
        self.push_line(ConsoleLineKind::Event, text.into());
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

    fn push_line(&mut self, kind: ConsoleLineKind, text: String) {
        if self.config.max_output_lines == 0 {
            return;
        }
        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.saturating_add(1);
        self.output.push_back(ConsoleLine {
            sequence,
            kind,
            text,
        });
        while self.output.len() > self.config.max_output_lines {
            self.output.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use cell_core::control::{ControlService, EntryFlags, Permission, Principal, VariableSpec};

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
}
