use super::{
    CommandOutput, ControlEntryView, ControlError, ControlVariableView, Principal, ValueSource,
    VariableChange,
};
use cell_permission::PrincipalId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestId(pub u64);

#[derive(Clone, Debug, PartialEq)]
pub enum ControlOperation {
    ExecuteLine(String),
    Get {
        name: String,
    },
    Set {
        name: String,
        value: String,
        source: ValueSource,
    },
    Reset {
        name: String,
        source: ValueSource,
    },
    Save {
        name: String,
    },
    Describe {
        name: String,
    },
    List {
        prefix: String,
    },
    Invoke {
        name: String,
        arguments: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ControlRequest {
    pub id: RequestId,
    pub principal: Principal,
    pub target: String,
    pub operation: ControlOperation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlStatus {
    Succeeded,
    Accepted,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ControlPayload {
    None,
    Variable(ControlVariableView),
    Entry(ControlEntryView),
    Entries(Vec<ControlEntryView>),
    Command(CommandOutput),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ControlResponse {
    pub request_id: RequestId,
    pub status: ControlStatus,
    pub message: String,
    pub payload: ControlPayload,
    pub error: Option<ControlError>,
}

impl ControlResponse {
    pub(crate) fn success(
        request_id: RequestId,
        message: impl Into<String>,
        payload: ControlPayload,
    ) -> Self {
        Self {
            request_id,
            status: ControlStatus::Succeeded,
            message: message.into(),
            payload,
            error: None,
        }
    }

    pub(crate) fn accepted(
        request_id: RequestId,
        message: impl Into<String>,
        payload: ControlPayload,
    ) -> Self {
        Self {
            request_id,
            status: ControlStatus::Accepted,
            message: message.into(),
            payload,
            error: None,
        }
    }

    pub(crate) fn failure(request_id: RequestId, error: ControlError) -> Self {
        Self {
            request_id,
            status: ControlStatus::Failed,
            message: error.to_string(),
            payload: ControlPayload::None,
            error: Some(error),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ControlEvent {
    pub sequence: u64,
    pub kind: ControlEventKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ControlEventKind {
    Response(Box<ControlResponse>),
    VariableChanged(VariableChange),
    TaskProgress {
        task_id: u64,
        progress: f32,
        message: String,
    },
    TaskCompleted {
        task_id: u64,
        result: Result<String, ControlError>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    pub sequence: u64,
    pub request_id: RequestId,
    pub principal_id: PrincipalId,
    pub principal: String,
    pub target: String,
    pub line: String,
}
