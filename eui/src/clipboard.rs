//! Window-scoped clipboard requests and deferred edit completion.
//!
//! Hosts own clipboard APIs. Editors only emit intents and accept validated
//! completions; a failed write can never authorize deleting selected text.

use std::collections::{HashMap, VecDeque};
use uuid::Uuid;

use crate::WidgetId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ClipboardSessionId(Uuid);

impl Default for ClipboardSessionId {
    fn default() -> Self {
        Self::new()
    }
}
impl ClipboardSessionId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ClipboardRequestId(Uuid);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardOperation {
    Copy,
    Cut,
    Paste,
}

/// An editor lease. Focus generation detects focus-away-and-back as well as
/// window deactivation; edit revision includes selection/caret/composition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipboardTarget {
    pub widget: WidgetId,
    pub edit_revision: u64,
    pub focus_generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardRequest {
    pub id: ClipboardRequestId,
    pub session: ClipboardSessionId,
    pub operation: ClipboardOperation,
    pub target: Option<ClipboardTarget>,
    /// Captured selection for writes; None for a read request.
    pub text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardFailure {
    Unavailable,
    PermissionDenied,
    Platform(String),
    InvalidResponse,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardCompletion {
    pub id: ClipboardRequestId,
    pub session: ClipboardSessionId,
    /// Writes return Ok(None); reads return Ok(Some(text)).
    pub result: Result<Option<String>, ClipboardFailure>,
}

impl ClipboardRequest {
    pub fn completion(
        &self,
        result: Result<Option<String>, ClipboardFailure>,
    ) -> ClipboardCompletion {
        ClipboardCompletion {
            id: self.id,
            session: self.session,
            result,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardRejection {
    UnknownRequest,
    StaleTarget,
    TargetUnavailable,
    /// The oldest unresolved request exceeded the bounded pending queue.
    Superseded,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardStatus {
    Copied,
    Applied,
    Failed(ClipboardFailure),
    Rejected(ClipboardRejection),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardReport {
    pub id: ClipboardRequestId,
    pub operation: Option<ClipboardOperation>,
    pub status: ClipboardStatus,
}

/// Current editor state, read without mutating or accessing the platform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardSnapshot {
    pub edit_revision: u64,
    pub selected_text: Option<String>,
    pub can_cut: bool,
    pub can_paste: bool,
}

/// Widget output captured at the point where the command is routed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardIntent {
    pub source: WidgetId,
    pub edit_revision: u64,
    pub operation: ClipboardOperation,
    /// Selection on writes, or an already-delivered native paste payload.
    pub text: Option<String>,
}

/// A platform-confirmed mutation; the editor must still check its revision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardEdit {
    pub target: ClipboardTarget,
    pub operation: ClipboardOperation,
    pub text: Option<String>,
}

/// Clipboard transport for application editors that do not edit a Widget's text.
/// The caller owns its domain lease and applies returned intents through its command port.
/// Completion must be evaluated after the current ordered input has changed focus/selection.
#[derive(Default)]
pub struct ClipboardClient {
    transactions: ClipboardTransactions,
}

pub struct ClipboardClientResult {
    pub report: ClipboardReport,
    pub edit: Option<ClipboardEdit>,
}

impl ClipboardClient {
    pub fn session(&self) -> ClipboardSessionId {
        self.transactions.session()
    }

    pub fn reset(&mut self) {
        self.transactions.reset(ClipboardSessionId::new());
    }

    pub fn request(
        &mut self,
        target: ClipboardTarget,
        operation: ClipboardOperation,
        text: Option<String>,
    ) -> ClipboardRequest {
        self.transactions.request(Some(target), operation, text)
    }

    pub fn complete(
        &mut self,
        completion: ClipboardCompletion,
        current: Option<ClipboardTarget>,
    ) -> ClipboardClientResult {
        let decision = self.transactions.complete(completion, current);
        ClipboardClientResult {
            report: decision.report,
            edit: decision.edit,
        }
    }

    pub fn take_reports(&mut self) -> Vec<ClipboardReport> {
        self.transactions.take_reports()
    }
}

pub(crate) struct ClipboardDecision {
    pub report: ClipboardReport,
    pub edit: Option<ClipboardEdit>,
    pub copied: Option<(ClipboardTarget, String)>,
}

#[derive(Default)]
pub(crate) struct ClipboardTransactions {
    session: ClipboardSessionId,
    pending: HashMap<ClipboardRequestId, ClipboardRequest>,
    order: VecDeque<ClipboardRequestId>,
    reports: Vec<ClipboardReport>,
}

impl ClipboardTransactions {
    pub fn session(&self) -> ClipboardSessionId {
        self.session
    }

    pub fn reset(&mut self, session: ClipboardSessionId) {
        self.session = session;
        self.pending.clear();
        self.order.clear();
        self.reports.clear();
    }

    pub fn take_reports(&mut self) -> Vec<ClipboardReport> {
        std::mem::take(&mut self.reports)
    }

    pub fn request(
        &mut self,
        target: Option<ClipboardTarget>,
        operation: ClipboardOperation,
        text: Option<String>,
    ) -> ClipboardRequest {
        let request = ClipboardRequest {
            id: ClipboardRequestId(Uuid::new_v4()),
            session: self.session,
            target,
            operation,
            text,
        };
        const MAX_PENDING: usize = 64;
        if self.pending.len() == MAX_PENDING
            && let Some(id) = self.order.pop_front()
            && let Some(old) = self.pending.remove(&id)
        {
            self.reports.push(ClipboardReport {
                id,
                operation: Some(old.operation),
                status: ClipboardStatus::Rejected(ClipboardRejection::Superseded),
            });
        }
        self.order.push_back(request.id);
        self.pending.insert(request.id, request.clone());
        request
    }

    pub fn complete(
        &mut self,
        completion: ClipboardCompletion,
        current: Option<ClipboardTarget>,
    ) -> ClipboardDecision {
        if completion.session != self.session || !self.pending.contains_key(&completion.id) {
            return ClipboardDecision {
                report: ClipboardReport {
                    id: completion.id,
                    operation: None,
                    status: ClipboardStatus::Rejected(ClipboardRejection::UnknownRequest),
                },
                edit: None,
                copied: None,
            };
        }
        let request = self
            .pending
            .remove(&completion.id)
            .expect("pending request checked");
        self.order.retain(|id| *id != request.id);
        let mut report = ClipboardReport {
            id: request.id,
            operation: Some(request.operation),
            status: ClipboardStatus::Applied,
        };
        let text = match completion.result {
            Ok(text) => text,
            Err(error) => {
                report.status = ClipboardStatus::Failed(error);
                return ClipboardDecision {
                    report,
                    edit: None,
                    copied: None,
                };
            }
        };
        if request.operation != ClipboardOperation::Paste && text.is_some() {
            report.status = ClipboardStatus::Failed(ClipboardFailure::InvalidResponse);
            return ClipboardDecision {
                report,
                edit: None,
                copied: None,
            };
        }
        if request.operation == ClipboardOperation::Copy {
            report.status = ClipboardStatus::Copied;
            return ClipboardDecision {
                report,
                edit: None,
                copied: request.target.zip(request.text),
            };
        }
        let Some(target) = request.target.filter(|target| Some(*target) == current) else {
            report.status = ClipboardStatus::Rejected(ClipboardRejection::StaleTarget);
            return ClipboardDecision {
                report,
                edit: None,
                copied: None,
            };
        };
        if request.operation == ClipboardOperation::Paste && text.is_none() {
            report.status = ClipboardStatus::Failed(ClipboardFailure::InvalidResponse);
            return ClipboardDecision {
                report,
                edit: None,
                copied: None,
            };
        }
        ClipboardDecision {
            report,
            copied: None,
            edit: Some(ClipboardEdit {
                target,
                operation: request.operation,
                text,
            }),
        }
    }
}

#[cfg(test)]
mod client_tests {
    use super::*;

    fn target() -> ClipboardTarget {
        ClipboardTarget {
            widget: WidgetId::new_v4(),
            edit_revision: 4,
            focus_generation: 7,
        }
    }

    #[test]
    fn application_cut_waits_for_success_and_rejects_focus_or_revision_change() {
        let mut client = ClipboardClient::default();
        let initial = target();
        let failed = client.request(initial, ClipboardOperation::Cut, Some("fragment".into()));
        let result = client.complete(
            failed.completion(Err(ClipboardFailure::PermissionDenied)),
            Some(initial),
        );
        assert!(result.edit.is_none());
        assert_eq!(
            result.report.status,
            ClipboardStatus::Failed(ClipboardFailure::PermissionDenied)
        );
        for current in [
            ClipboardTarget {
                focus_generation: 9,
                ..initial
            },
            ClipboardTarget {
                edit_revision: 5,
                ..initial
            },
        ] {
            let request = client.request(initial, ClipboardOperation::Cut, Some("fragment".into()));
            let result = client.complete(request.completion(Ok(None)), Some(current));
            assert!(result.edit.is_none());
            assert_eq!(
                result.report.status,
                ClipboardStatus::Rejected(ClipboardRejection::StaleTarget)
            );
        }
        let request = client.request(initial, ClipboardOperation::Cut, Some("fragment".into()));
        let result = client.complete(request.completion(Ok(None)), Some(initial));
        assert_eq!(result.edit.unwrap().operation, ClipboardOperation::Cut);
    }

    #[test]
    fn application_clipboard_reset_and_duplicate_completion_never_repeat_edits() {
        let mut client = ClipboardClient::default();
        let target = target();
        let request = client.request(target, ClipboardOperation::Paste, None);
        let completion = request.completion(Ok(Some("fragment".into())));
        assert!(
            client
                .complete(completion.clone(), Some(target))
                .edit
                .is_some()
        );
        assert!(client.complete(completion, Some(target)).edit.is_none());
        let request = client.request(target, ClipboardOperation::Cut, Some("fragment".into()));
        client.reset();
        assert!(
            client
                .complete(request.completion(Ok(None)), Some(target))
                .edit
                .is_none()
        );
    }
}
