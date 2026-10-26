//! 窗口作用域的剪贴板请求与延后编辑完成。
//!
//! 宿主拥有平台剪贴板 API。编辑控件仅发出意图并接受已校验的完成结果；
//! 写入失败绝不能授权删除选中文本。

use std::collections::{HashMap, VecDeque};
use uuid::Uuid;

use crate::WidgetId;

/// 窗口剪贴板会话身份；重新绑定窗口时更新，拒绝旧会话的迟到完成。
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

/// 一次剪贴板传输的唯一身份，用于匹配完成并防止重复消费。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ClipboardRequestId(Uuid);

/// 复制、剪切或粘贴意图；剪切删除须等待写入成功及租约校验。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardOperation {
    Copy,
    Cut,
    Paste,
}

/// 编辑控件租约。焦点代次识别移开再返回和窗口失活；
/// 编辑修订还涵盖选择、光标与输入法组合状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipboardTarget {
    pub widget: WidgetId,
    pub edit_revision: u64,
    pub focus_generation: u64,
}

/// 交给平台宿主执行一次的传输请求，拥有会话、请求身份和捕获的编辑租约。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardRequest {
    pub id: ClipboardRequestId,
    pub session: ClipboardSessionId,
    pub operation: ClipboardOperation,
    pub target: Option<ClipboardTarget>,
    /// 写请求捕获的选区；读请求为 None。
    pub text: Option<String>,
}

/// 平台传输失败或完成响应不符合读写协议的原因。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardFailure {
    Unavailable,
    PermissionDenied,
    Platform(String),
    InvalidResponse,
}

/// 宿主返回的一次平台传输结果；仍须在当前编辑状态上校验租约后应用。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardCompletion {
    pub id: ClipboardRequestId,
    pub session: ClipboardSessionId,
    /// 写返回 Ok(None)，读返回 Ok(Some(text))。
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

/// 完成结果因身份、目标或有界队列退役而无法应用的原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardRejection {
    UnknownRequest,
    StaleTarget,
    TargetUnavailable,
    /// 最早的未完成请求已超出有界待处理队列。
    Superseded,
}

/// 一次请求的复制、应用、失败或拒绝终态。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardStatus {
    Copied,
    Applied,
    Failed(ClipboardFailure),
    Rejected(ClipboardRejection),
}

/// 请求结果的只读回执，不携带可再次应用的编辑授权。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardReport {
    pub id: ClipboardRequestId,
    pub operation: Option<ClipboardOperation>,
    pub status: ClipboardStatus,
}

/// 只读的当前编辑状态，不修改控件，也不访问平台。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardSnapshot {
    pub edit_revision: u64,
    pub selected_text: Option<String>,
    pub can_cut: bool,
    pub can_paste: bool,
}

/// 命令路由当时捕获的控件输出。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardIntent {
    pub source: WidgetId,
    pub edit_revision: u64,
    pub operation: ClipboardOperation,
    /// 写请求的选区，或已经送达的原生粘贴载荷。
    pub text: Option<String>,
}

/// 平台已确认的修改；编辑控件仍须校验自身修订。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardEdit {
    pub target: ClipboardTarget,
    pub operation: ClipboardOperation,
    pub text: Option<String>,
}

/// 供不编辑 Widget 文本的应用编辑器使用的剪贴板传输。
/// 调用者拥有领域租约，并通过自己的命令端口应用返回意图。
/// 必须在当前保序输入改变焦点/选择之后评估完成结果。
#[derive(Default)]
pub struct ClipboardClient {
    transactions: ClipboardTransactions,
}

/// 应用编辑器取得的传输回执及可选已校验编辑意图。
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

/// 事务队列的内部裁决，区分报告、可应用修改和成功复制的文本。
pub(crate) struct ClipboardDecision {
    pub report: ClipboardReport,
    pub edit: Option<ClipboardEdit>,
    pub copied: Option<(ClipboardTarget, String)>,
}

/// 窗口会话内唯一剪贴板请求账本，拥有有界待处理队列并消费完成一次。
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
